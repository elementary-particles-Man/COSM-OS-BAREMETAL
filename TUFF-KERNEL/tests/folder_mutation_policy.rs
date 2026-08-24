use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tuff_kernel::security::s::{
    Authority, AuthorityKind, ExecSec, InternalDecision, OperationClass, SecId, SecPermission,
    UserSec,
};
use tuff_kernel::storage::folder_policy::{FolderMutationPolicy, PolicyTransformError};
use tuff_kernel::storage::logical_io::{
    LogicalIoBoundary, LogicalIoSecurityContext, LogicalOutcome, PipelineError,
};

extern crate alloc;

#[test]
fn test_normal_policy() {
    let policy = FolderMutationPolicy::Normal;
    let incoming = b"ABC";

    let result = policy.transform_payload(incoming, Some(b"OLD")).unwrap();
    assert_eq!(result, b"ABC");

    let result_none = policy.transform_payload(incoming, None).unwrap();
    assert_eq!(result_none, b"ABC");
}

#[test]
fn test_append_only_existing() {
    let policy = FolderMutationPolicy::AppendOnly;
    let result = policy.transform_payload(b"DEF", Some(b"ABC")).unwrap();
    assert_eq!(result, b"ABCDEF");
}

#[test]
fn test_append_only_existing_empty() {
    let policy = FolderMutationPolicy::AppendOnly;
    let result = policy.transform_payload(b"DEF", Some(b"")).unwrap();
    assert_eq!(result, b"DEF");
}

#[test]
fn test_append_only_absent() {
    let policy = FolderMutationPolicy::AppendOnly;
    let result = policy.transform_payload(b"DEF", None).unwrap();
    assert_eq!(result, b"DEF");
}

fn setup_context(perm: SecPermission) -> (UserSec, ExecSec, SecId) {
    let mut user = UserSec::empty();
    let mut exec = ExecSec::empty();
    let secid = SecId(10);
    let auth = Authority {
        kind: AuthorityKind::SecPolicy,
    };
    user.mutate(secid, perm, &auth).unwrap();
    exec.mutate(secid, perm, &auth).unwrap();
    (user, exec, secid)
}

#[test]
fn test_pipeline_counts_and_flow() {
    let (admin_u, admin_e, resource_secid) = setup_context(SecPermission::Admin);
    let admin_ctx = LogicalIoSecurityContext {
        user: &admin_u,
        exec: &admin_e,
    };

    // 1. Normal: current reader invocation count = 0, downstream writer = 1
    let read_count = Arc::new(AtomicUsize::new(0));
    let write_count = Arc::new(AtomicUsize::new(0));

    let rc = read_count.clone();
    let wc = write_count.clone();
    let outcome = LogicalIoBoundary::execute_policy_secured_write(
        &admin_ctx,
        resource_secid,
        FolderMutationPolicy::Normal,
        b"ABC",
        || {
            rc.fetch_add(1, Ordering::SeqCst);
            Ok(Some(b"OLD".to_vec()))
        },
        |data| {
            wc.fetch_add(1, Ordering::SeqCst);
            assert_eq!(data, b"ABC");
            Ok(())
        },
    );
    assert!(matches!(outcome, LogicalOutcome::Forwarded(Ok(()))));
    assert_eq!(read_count.load(Ordering::SeqCst), 0);
    assert_eq!(write_count.load(Ordering::SeqCst), 1);

    // 2. AppendOnly: current reader invocation count = 1, downstream writer = 1
    read_count.store(0, Ordering::SeqCst);
    write_count.store(0, Ordering::SeqCst);
    let rc = read_count.clone();
    let wc = write_count.clone();
    let outcome = LogicalIoBoundary::execute_policy_secured_write(
        &admin_ctx,
        resource_secid,
        FolderMutationPolicy::AppendOnly,
        b"DEF",
        || {
            rc.fetch_add(1, Ordering::SeqCst);
            Ok(Some(b"ABC".to_vec()))
        },
        |data| {
            wc.fetch_add(1, Ordering::SeqCst);
            assert_eq!(data, b"ABCDEF");
            Ok(())
        },
    );
    assert!(matches!(outcome, LogicalOutcome::Forwarded(Ok(()))));
    assert_eq!(read_count.load(Ordering::SeqCst), 1);
    assert_eq!(write_count.load(Ordering::SeqCst), 1);

    // 3. AppendOnly current read failure -> downstream = 0
    read_count.store(0, Ordering::SeqCst);
    write_count.store(0, Ordering::SeqCst);
    let rc = read_count.clone();
    let wc = write_count.clone();
    let outcome = LogicalIoBoundary::execute_policy_secured_write(
        &admin_ctx,
        resource_secid,
        FolderMutationPolicy::AppendOnly,
        b"DEF",
        || {
            rc.fetch_add(1, Ordering::SeqCst);
            Err(())
        },
        |data| {
            wc.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    );
    assert!(matches!(
        outcome,
        LogicalOutcome::Forwarded(Err(PipelineError::ReadCurrentFailed))
    ));
    assert_eq!(read_count.load(Ordering::SeqCst), 1);
    assert_eq!(write_count.load(Ordering::SeqCst), 0);
}

#[test]
fn test_security_gate_denial() {
    let (readonly_u, readonly_e, resource_secid) = setup_context(SecPermission::ReadOnly);
    let readonly_ctx = LogicalIoSecurityContext {
        user: &readonly_u,
        exec: &readonly_e,
    };

    let read_count = Arc::new(AtomicUsize::new(0));
    let write_count = Arc::new(AtomicUsize::new(0));

    let rc = read_count.clone();
    let wc = write_count.clone();

    // S ReadOnly + write + AppendOnly -> Deny (SuppressNoMutation usually)
    let outcome = LogicalIoBoundary::execute_policy_secured_write(
        &readonly_ctx,
        resource_secid,
        FolderMutationPolicy::AppendOnly,
        b"DEF",
        || {
            rc.fetch_add(1, Ordering::SeqCst);
            Ok(Some(b"ABC".to_vec()))
        },
        |data| {
            wc.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    );

    assert_eq!(outcome, LogicalOutcome::SuppressedNoMutation);
    assert_eq!(read_count.load(Ordering::SeqCst), 0);
    assert_eq!(write_count.load(Ordering::SeqCst), 0);

    // Deny explicit
    let (deny_u, deny_e, resource_secid2) = setup_context(SecPermission::Deny);
    let deny_ctx = LogicalIoSecurityContext {
        user: &deny_u,
        exec: &deny_e,
    };
    let outcome2 = LogicalIoBoundary::execute_policy_secured_write(
        &deny_ctx,
        resource_secid2,
        FolderMutationPolicy::AppendOnly,
        b"DEF",
        || Ok(Some(b"".to_vec())),
        |_| Ok(()),
    );
    assert_eq!(outcome2, LogicalOutcome::SuppressedNoMutation);
}

#[test]
fn test_s02_deny_list_search_invisible() {
    let (deny_u, deny_e, resource_secid) = setup_context(SecPermission::Deny);

    // S Deny List/Search -> callback=0 and Invisible
    let decision = tuff_kernel::security::s::authorize_same_secid(
        OperationClass::Lookup,
        &deny_u,
        &deny_e,
        resource_secid,
    );
    assert_eq!(decision, InternalDecision::Invisible);

    let mut cb = 0;
    let res = tuff_kernel::security::s::EnforcementWrapper::execute(decision, || {
        cb += 1;
    });
    assert_eq!(res, Err(InternalDecision::Invisible));
    assert_eq!(cb, 0);
}
