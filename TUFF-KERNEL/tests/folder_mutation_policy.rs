#![cfg(not(target_os = "uefi"))]
extern crate alloc;

#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}

pub mod security {
    pub mod s {
        include!("../src/security/s.rs");

        type TestAuth = Authority;

        pub fn create_test_authority() -> TestAuth {
            Authority /* test-only mint */ {
                kind: AuthorityKind::SecPolicy,
            }
        }
    }
}

pub mod storage {
    pub mod block_device {
        include!("../src/storage/block_device.rs");
    }
    pub mod replica_3n {
        include!("../src/storage/replica_3n.rs");
    }
    pub mod physical_rw_queue {
        include!("../src/storage/physical_rw_queue.rs");
    }
    pub mod folder_policy {
        include!("../src/storage/folder_policy.rs");
    }
    pub mod j_guard {
        include!("../src/storage/j_guard.rs");
    }
    pub mod n_state {
        include!("../src/storage/n_state.rs");
    }
    pub mod n_auto_commit {
        include!("../src/storage/n_auto_commit.rs");
    }
    pub mod n_mode {
        include!("../src/storage/n_mode.rs");
    }
    pub mod verified_candidate {
        include!("../src/storage/verified_candidate.rs");
    }
    pub mod n_j_publication {
        include!("../src/storage/n_j_publication.rs");
    }
}

#[path = "../src/storage/logical_io.rs"]
pub mod logical_io;

#[cfg(test)]
mod tests {
    use super::logical_io::{
        LogicalIoBoundary, LogicalIoSecurityContext, LogicalOutcome, PipelineError,
    };
    use super::security::s::{
        create_test_authority, ExecSec, InternalDecision, OperationClass, SecId, SecPermission,
        UserSec,
    };
    use super::storage::folder_policy::{FolderMutationPolicy, PolicyTransformError};
    use super::storage::physical_rw_queue::{
        DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition,
    };
    use alloc::vec::Vec;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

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
        let auth = create_test_authority();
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

        for op in [
            OperationClass::Lookup,
            OperationClass::List,
            OperationClass::Search,
        ] {
            let decision =
                super::security::s::authorize_same_secid(op, &deny_u, &deny_e, resource_secid);

            assert_eq!(decision, InternalDecision::Invisible);

            let mut cb = 0;
            let res = super::security::s::EnforcementWrapper::execute(decision, || {
                cb += 1;
            });
            assert_eq!(res, Err(InternalDecision::Invisible));
            assert_eq!(cb, 0);
        }
    }

    #[test]
    fn test_queue_adapter() {
        let (admin_u, admin_e, resource_secid) = setup_context(SecPermission::Admin);
        let admin_ctx = LogicalIoSecurityContext {
            user: &admin_u,
            exec: &admin_e,
        };

        let mut queue = PhysicalRwQueue::new();
        let request = PhysicalRwRequest {
            request_id: 1,
            data_type: DataType::UserData,
            issuer_id: 42,
            placement: PlacementCondition::DirectAccess,
            payload: b"INCOMING".to_vec(),
            completed: false,
        };

        let rc = Arc::new(AtomicUsize::new(0));
        let rc_clone = rc.clone();
        let outcome = LogicalIoBoundary::enqueue_policy_secured_write(
            &admin_ctx,
            resource_secid,
            FolderMutationPolicy::AppendOnly,
            request,
            &mut queue,
            || {
                rc_clone.fetch_add(1, Ordering::SeqCst);
                Ok(Some(b"OLD_".to_vec()))
            },
        );

        assert!(matches!(outcome, LogicalOutcome::Forwarded(Ok(()))));
        assert_eq!(rc.load(Ordering::SeqCst), 1);

        // Assert queue has exactly 1 element, payload is OLD_INCOMING
        assert_eq!(queue.requests().len(), 1);
        assert_eq!(queue.requests()[0].request_id, 1);
        assert_eq!(queue.requests()[0].payload, b"OLD_INCOMING");
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn test_denied_queue_adapter_does_not_read_transform_or_enqueue() {
        for permission in [SecPermission::Deny, SecPermission::ReadOnly] {
            let (user, exec, resource_secid) = setup_context(permission);
            let ctx = LogicalIoSecurityContext {
                user: &user,
                exec: &exec,
            };
            let mut queue = PhysicalRwQueue::new();
            let reads = Arc::new(AtomicUsize::new(0));
            let reads_clone = reads.clone();
            let request = PhysicalRwRequest {
                request_id: 2,
                data_type: DataType::UserData,
                issuer_id: 42,
                placement: PlacementCondition::DirectAccess,
                payload: b"INCOMING".to_vec(),
                completed: false,
            };

            let outcome = LogicalIoBoundary::enqueue_policy_secured_write(
                &ctx,
                resource_secid,
                FolderMutationPolicy::AppendOnly,
                request,
                &mut queue,
                || {
                    reads_clone.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(b"OLD".to_vec()))
                },
            );

            assert_eq!(outcome, LogicalOutcome::SuppressedNoMutation);
            assert_eq!(reads.load(Ordering::SeqCst), 0);
            assert_eq!(queue.process_next().unwrap(), None);
        }
    }
}
