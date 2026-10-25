#![cfg(not(target_os = "uefi"))]

mod security {
    pub mod s {
        include!("../src/security/s.rs");

        pub fn test_sec_policy_authority() -> Authority {
            Authority {
                kind: AuthorityKind::SecPolicy,
            }
        }
    }
    pub mod s_authority_api {
        include!("../src/security/s_authority_api.rs");
    }
}

use security::s::{test_sec_policy_authority, ExecSec, SecId, SecPermission, UserSec};
use security::s_authority_api::{
    test_resource, test_subject, KernelSAuthority, KernelSAuthorityApi, SAuthDecision,
    SAuthRequest, SOperation, TestAuthorityResolver,
};

fn bitmap(permission: SecPermission, secid: SecId) -> (UserSec, ExecSec) {
    let auth = test_sec_policy_authority();
    let mut user = UserSec::empty();
    let mut exec = ExecSec::empty();
    user.mutate(secid, permission, &auth).unwrap();
    exec.mutate(secid, permission, &auth).unwrap();
    (user, exec)
}

fn api_with(permission: SecPermission, secid: SecId) -> KernelSAuthorityApi {
    let (user, exec) = bitmap(permission, secid);
    let resolver = Box::leak(Box::new(TestAuthorityResolver {
        subjects: [
            (1, user, exec, secid),
            (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
            (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
            (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
        ],
        resources: [(2, secid), (0, SecId(0)), (0, SecId(0)), (0, SecId(0))],
    }));
    KernelSAuthorityApi::with_test_resolver(resolver)
}

fn request(operation: SOperation) -> SAuthRequest {
    SAuthRequest {
        subject: test_subject(1),
        resource: test_resource(2),
        operation,
    }
}

#[test]
fn read_write_and_admin_thresholds() {
    for permission in [
        SecPermission::ReadOnly,
        SecPermission::ReadWrite,
        SecPermission::Admin,
    ] {
        assert_eq!(
            api_with(permission, SecId(0)).authorize(&request(SOperation::Read)),
            SAuthDecision::Allow
        );
    }
    assert_eq!(
        api_with(SecPermission::Deny, SecId(0)).authorize(&request(SOperation::Read)),
        SAuthDecision::DenySilent
    );
    for permission in [SecPermission::ReadWrite, SecPermission::Admin] {
        assert_eq!(
            api_with(permission, SecId(0)).authorize(&request(SOperation::Write)),
            SAuthDecision::Allow
        );
    }
    for permission in [SecPermission::Deny, SecPermission::ReadOnly] {
        assert_eq!(
            api_with(permission, SecId(0)).authorize(&request(SOperation::Write)),
            SAuthDecision::DenySilent
        );
    }
}

#[test]
fn export_and_import_require_admin() {
    for operation in [SOperation::Export, SOperation::Import] {
        assert_eq!(
            api_with(SecPermission::Admin, SecId(0)).authorize(&request(operation)),
            SAuthDecision::Allow
        );
        assert_eq!(
            api_with(SecPermission::ReadWrite, SecId(0)).authorize(&request(operation)),
            SAuthDecision::DenySilent
        );
    }
}

#[test]
fn effective_permission_uses_min_for_all_combinations() {
    let perms = [
        SecPermission::Deny,
        SecPermission::ReadOnly,
        SecPermission::ReadWrite,
        SecPermission::Admin,
    ];
    let secid = SecId(255);
    for user_perm in perms {
        for exec_perm in perms {
            let auth = test_sec_policy_authority();
            let mut user = UserSec::empty();
            let mut exec = ExecSec::empty();
            user.mutate(secid, user_perm, &auth).unwrap();
            exec.mutate(secid, exec_perm, &auth).unwrap();
            let resolver = Box::leak(Box::new(TestAuthorityResolver {
                subjects: [
                    (1, user, exec, secid),
                    (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
                    (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
                    (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
                ],
                resources: [(2, secid), (0, SecId(0)), (0, SecId(0)), (0, SecId(0))],
            }));
            let api = KernelSAuthorityApi::with_test_resolver(resolver);
            let expected = if core::cmp::min(user_perm, exec_perm) >= SecPermission::ReadOnly {
                SAuthDecision::Allow
            } else {
                SAuthDecision::DenySilent
            };
            assert_eq!(api.authorize(&request(SOperation::Read)), expected);
        }
    }
}

#[test]
fn unresolved_references_and_production_boundary_are_unavailable() {
    let api = KernelSAuthorityApi::new();
    assert_eq!(
        api.authorize(&request(SOperation::Read)),
        SAuthDecision::Unavailable
    );
    let resolver = Box::leak(Box::new(TestAuthorityResolver {
        subjects: [
            (1, UserSec::empty(), ExecSec::empty(), SecId(0)),
            (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
            (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
            (0, UserSec::empty(), ExecSec::empty(), SecId(0)),
        ],
        resources: [(2, SecId(0)), (0, SecId(0)), (0, SecId(0)), (0, SecId(0))],
    }));
    let api = KernelSAuthorityApi::with_test_resolver(resolver);
    let mut unknown = request(SOperation::Read);
    unknown.subject = test_subject(999);
    assert_eq!(api.authorize(&unknown), SAuthDecision::Unavailable);
    unknown.subject = test_subject(1);
    unknown.resource = test_resource(999);
    assert_eq!(api.authorize(&unknown), SAuthDecision::Unavailable);
}
