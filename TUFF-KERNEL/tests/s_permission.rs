#![cfg(not(target_os = "uefi"))]
use core::mem::size_of;
use tuff_kernel::security::s::*;

#[test]
fn test_sec_bitmap_size() {
    assert_eq!(size_of::<SecBitmap>(), 64);
    assert_eq!(size_of::<UserSec>(), 64);
    assert_eq!(size_of::<ExecSec>(), 64);
}

#[test]
fn test_sec_permission_encode_decode() {
    assert_eq!(SecPermission::from_bits(0), SecPermission::Deny);
    assert_eq!(SecPermission::from_bits(1), SecPermission::ReadOnly);
    assert_eq!(SecPermission::from_bits(2), SecPermission::ReadWrite);
    assert_eq!(SecPermission::from_bits(3), SecPermission::Admin);

    // Test that the enum variants have the correct repr
    assert_eq!(SecPermission::Deny as u8, 0);
    assert_eq!(SecPermission::ReadOnly as u8, 1);
    assert_eq!(SecPermission::ReadWrite as u8, 2);
    assert_eq!(SecPermission::Admin as u8, 3);
}

#[test]
fn test_sec_bitmap_set_get() {
    let auth = Authority(AuthorityKind::SecPolicy);
    let mut user = UserSec::empty();

    // Set and get all 256 SECIDs
    for i in 0..=255 {
        let secid = SecId(i);
        assert_eq!(user.permission(secid), SecPermission::Deny);

        let perm = match i % 4 {
            0 => SecPermission::Deny,
            1 => SecPermission::ReadOnly,
            2 => SecPermission::ReadWrite,
            _ => SecPermission::Admin,
        };

        user.mutate(secid, perm, &auth).unwrap();
        assert_eq!(user.permission(secid), perm);
    }

    // Adjacent bits are not destroyed
    let mut exec = ExecSec::empty();
    exec.mutate(SecId(0), SecPermission::Admin, &auth).unwrap();
    exec.mutate(SecId(1), SecPermission::ReadOnly, &auth)
        .unwrap();
    exec.mutate(SecId(2), SecPermission::ReadWrite, &auth)
        .unwrap();
    exec.mutate(SecId(3), SecPermission::Deny, &auth).unwrap();

    assert_eq!(exec.permission(SecId(0)), SecPermission::Admin);
    assert_eq!(exec.permission(SecId(1)), SecPermission::ReadOnly);
    assert_eq!(exec.permission(SecId(2)), SecPermission::ReadWrite);
    assert_eq!(exec.permission(SecId(3)), SecPermission::Deny);
}

#[test]
fn test_effective_permission() {
    let auth = Authority(AuthorityKind::SecPolicy);
    let mut user = UserSec::empty();
    let mut exec = ExecSec::empty();
    let secid = SecId(42);

    let perms = [
        SecPermission::Deny,
        SecPermission::ReadOnly,
        SecPermission::ReadWrite,
        SecPermission::Admin,
    ];

    for &u in &perms {
        for &e in &perms {
            user.mutate(secid, u, &auth).unwrap();
            exec.mutate(secid, e, &auth).unwrap();

            let eff = effective_permission(&user, &exec, secid);
            let expected = if u < e { u } else { e };
            assert_eq!(eff, expected);
        }
    }
}

#[test]
fn test_same_secid_authorization() {
    let auth = Authority(AuthorityKind::SecPolicy);
    let mut user = UserSec::empty();
    let mut exec = ExecSec::empty();
    let secid = SecId(10);

    let set_eff = |u: &mut UserSec, e: &mut ExecSec, p: SecPermission| {
        u.mutate(secid, p, &auth).unwrap();
        e.mutate(secid, p, &auth).unwrap();
    };

    // Deny
    set_eff(&mut user, &mut exec, SecPermission::Deny);
    assert_eq!(
        authorize_same_secid(OperationClass::Lookup, &user, &exec, secid),
        InternalDecision::Invisible
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Read, &user, &exec, secid),
        InternalDecision::DenyNoData
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Write, &user, &exec, secid),
        InternalDecision::SuppressNoMutation
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Admin, &user, &exec, secid),
        InternalDecision::SuppressNoMutation
    );

    // ReadOnly
    set_eff(&mut user, &mut exec, SecPermission::ReadOnly);
    assert_eq!(
        authorize_same_secid(OperationClass::Lookup, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Read, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Write, &user, &exec, secid),
        InternalDecision::SuppressNoMutation
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Admin, &user, &exec, secid),
        InternalDecision::SuppressNoMutation
    );

    // ReadWrite
    set_eff(&mut user, &mut exec, SecPermission::ReadWrite);
    assert_eq!(
        authorize_same_secid(OperationClass::Lookup, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Read, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Write, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Admin, &user, &exec, secid),
        InternalDecision::SuppressNoMutation
    );

    // Admin
    set_eff(&mut user, &mut exec, SecPermission::Admin);
    assert_eq!(
        authorize_same_secid(OperationClass::Lookup, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Read, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Write, &user, &exec, secid),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_same_secid(OperationClass::Admin, &user, &exec, secid),
        InternalDecision::Allow
    );
}

#[test]
fn test_cross_secid_authorization() {
    let auth = Authority(AuthorityKind::SecPolicy);
    let mut user = UserSec::empty();
    let mut exec = ExecSec::empty();
    let src = SecId(1);
    let dst = SecId(2);

    // Both admin
    user.mutate(src, SecPermission::Admin, &auth).unwrap();
    exec.mutate(src, SecPermission::Admin, &auth).unwrap();
    user.mutate(dst, SecPermission::Admin, &auth).unwrap();
    exec.mutate(dst, SecPermission::Admin, &auth).unwrap();

    assert_eq!(
        authorize_cross_secid(CrossOperationClass::CrossCopy, &user, &exec, src, dst),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::CrossMove, &user, &exec, src, dst),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::Export, &user, &exec, src, dst),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::Import, &user, &exec, src, dst),
        InternalDecision::Allow
    );

    // Src Admin, Dst RO
    user.mutate(dst, SecPermission::ReadOnly, &auth).unwrap();
    exec.mutate(dst, SecPermission::ReadOnly, &auth).unwrap();
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::CrossCopy, &user, &exec, src, dst),
        InternalDecision::SuppressNoMutation
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::CrossMove, &user, &exec, src, dst),
        InternalDecision::SuppressNoMutation
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::Export, &user, &exec, src, dst),
        InternalDecision::Allow
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::Import, &user, &exec, src, dst),
        InternalDecision::SuppressNoMutation
    );

    // Src RO, Dst Admin
    user.mutate(src, SecPermission::ReadOnly, &auth).unwrap();
    exec.mutate(src, SecPermission::ReadOnly, &auth).unwrap();
    user.mutate(dst, SecPermission::Admin, &auth).unwrap();
    exec.mutate(dst, SecPermission::Admin, &auth).unwrap();
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::CrossCopy, &user, &exec, src, dst),
        InternalDecision::SuppressNoMutation
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::CrossMove, &user, &exec, src, dst),
        InternalDecision::SuppressNoMutation
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::Export, &user, &exec, src, dst),
        InternalDecision::SuppressNoMutation
    );
    assert_eq!(
        authorize_cross_secid(CrossOperationClass::Import, &user, &exec, src, dst),
        InternalDecision::Allow
    );
}

#[test]
fn test_authority_mutation() {
    let mut user = UserSec::empty();
    let secid = SecId(10);

    let authorities = [
        Authority(AuthorityKind::RootTopology),
        Authority(AuthorityKind::SysMaintenance),
        Authority(AuthorityKind::DevHardware),
        Authority(AuthorityKind::UserManagement),
    ];

    for auth in authorities {
        assert_eq!(
            user.mutate(secid, SecPermission::Admin, &auth),
            Err("Unauthorized to mutate UserSec bitmap")
        );
    }

    // Only SecPolicy can mutate
    let sec_auth = Authority(AuthorityKind::SecPolicy);
    assert!(user.mutate(secid, SecPermission::Admin, &sec_auth).is_ok());
}

#[test]
fn test_denied_no_mutation() {
    let mut callback_count = 0;

    let auth = Authority(AuthorityKind::SecPolicy);
    let mut user = UserSec::empty();
    let mut exec = ExecSec::empty();
    let secid = SecId(0);

    // Effective is Deny
    user.mutate(secid, SecPermission::Deny, &auth).unwrap();
    exec.mutate(secid, SecPermission::Deny, &auth).unwrap();

    let decision = authorize_same_secid(OperationClass::Write, &user, &exec, secid);

    let res = EnforcementWrapper::execute(decision, || {
        callback_count += 1;
        "mutated"
    });

    assert_eq!(res, Err(InternalDecision::SuppressNoMutation));
    assert_eq!(callback_count, 0); // Downstream callback NEVER called

    // Now allow
    user.mutate(secid, SecPermission::ReadWrite, &auth).unwrap();
    exec.mutate(secid, SecPermission::ReadWrite, &auth).unwrap();

    let decision2 = authorize_same_secid(OperationClass::Write, &user, &exec, secid);
    let res2 = EnforcementWrapper::execute(decision2, || {
        callback_count += 1;
        "mutated"
    });

    assert_eq!(res2, Ok("mutated"));
    assert_eq!(callback_count, 1);
}
