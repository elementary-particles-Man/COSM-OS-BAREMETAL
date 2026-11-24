#![cfg(not(target_os = "uefi"))]
extern crate alloc;

#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}

pub mod security {
    pub mod s {
        include!("../src/security/s.rs");

        pub fn create_test_authority() -> Authority {
            Authority {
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
    use crate::logical_io::{LogicalIoBoundary, LogicalIoSecurityContext, LogicalOutcome};
    use crate::security::s::{
        create_test_authority, AuthorityKind, CrossOperationClass, ExecSec, OperationClass, SecId,
        SecPermission, UserSec,
    };
    use crate::storage::physical_rw_queue::{
        DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition,
    };

    fn setup_context(
        secid: SecId,
        user_perm: SecPermission,
        exec_perm: SecPermission,
    ) -> (UserSec, ExecSec) {
        let auth = create_test_authority();
        let mut user = UserSec::empty();
        let mut exec = ExecSec::empty();
        user.mutate(secid, user_perm, &auth).unwrap();
        exec.mutate(secid, exec_perm, &auth).unwrap();
        (user, exec)
    }

    #[test]
    fn test_production_path_no_mutation_invariant() {
        let secid = SecId(10);

        // Deny write => callback 0
        let (u, e) = setup_context(secid, SecPermission::Deny, SecPermission::Deny);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_same(&ctx, secid, OperationClass::Write, || {
            cb_count += 1;
            "mutated"
        });
        assert_eq!(res, LogicalOutcome::SuppressedNoMutation);
        assert_eq!(cb_count, 0);

        // ReadOnly write => callback 0
        let (u, e) = setup_context(secid, SecPermission::ReadOnly, SecPermission::ReadOnly);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_same(&ctx, secid, OperationClass::Write, || {
            cb_count += 1;
            "mutated"
        });
        assert_eq!(res, LogicalOutcome::SuppressedNoMutation);
        assert_eq!(cb_count, 0);

        // ReadWrite write => callback 1
        let (u, e) = setup_context(secid, SecPermission::ReadWrite, SecPermission::ReadWrite);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_same(&ctx, secid, OperationClass::Write, || {
            cb_count += 1;
            "mutated"
        });
        assert_eq!(res, LogicalOutcome::Forwarded("mutated"));
        assert_eq!(cb_count, 1);

        // Admin write => callback 1
        let (u, e) = setup_context(secid, SecPermission::Admin, SecPermission::Admin);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_same(&ctx, secid, OperationClass::Write, || {
            cb_count += 1;
            "mutated"
        });
        assert_eq!(res, LogicalOutcome::Forwarded("mutated"));
        assert_eq!(cb_count, 1);

        // Deny read => read callback 0
        let (u, e) = setup_context(secid, SecPermission::Deny, SecPermission::Deny);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_same(&ctx, secid, OperationClass::Read, || {
            cb_count += 1;
            "read"
        });
        assert_eq!(res, LogicalOutcome::DenyNoData);
        assert_eq!(cb_count, 0);

        // ReadOnly read => read callback 1
        let (u, e) = setup_context(secid, SecPermission::ReadOnly, SecPermission::ReadOnly);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_same(&ctx, secid, OperationClass::Read, || {
            cb_count += 1;
            "read"
        });
        assert_eq!(res, LogicalOutcome::Forwarded("read"));
        assert_eq!(cb_count, 1);

        // Deny lookup => callback 0 and Invisible
        let (u, e) = setup_context(secid, SecPermission::Deny, SecPermission::Deny);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_same(&ctx, secid, OperationClass::Lookup, || {
            cb_count += 1;
            "lookup"
        });
        assert_eq!(res, LogicalOutcome::Invisible);
        assert_eq!(cb_count, 0);

        // CrossCopy Admin/Admin => allow
        let src = SecId(1);
        let dst = SecId(2);
        let auth = create_test_authority();
        let mut u = UserSec::empty();
        let mut e = ExecSec::empty();
        u.mutate(src, SecPermission::Admin, &auth).unwrap();
        e.mutate(src, SecPermission::Admin, &auth).unwrap();
        u.mutate(dst, SecPermission::Admin, &auth).unwrap();
        e.mutate(dst, SecPermission::Admin, &auth).unwrap();
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };

        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_cross(
            &ctx,
            src,
            dst,
            CrossOperationClass::CrossCopy,
            || {
                cb_count += 1;
                "cross_copied"
            },
        );
        assert_eq!(res, LogicalOutcome::Forwarded("cross_copied"));
        assert_eq!(cb_count, 1);

        // CrossMove Admin/Admin => allow
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_cross(
            &ctx,
            src,
            dst,
            CrossOperationClass::CrossMove,
            || {
                cb_count += 1;
                "cross_moved"
            },
        );
        assert_eq!(res, LogicalOutcome::Forwarded("cross_moved"));
        assert_eq!(cb_count, 1);

        // CrossMove Admin/RO => deny
        let mut u2 = UserSec::empty();
        let mut e2 = ExecSec::empty();
        u2.mutate(src, SecPermission::Admin, &auth).unwrap();
        e2.mutate(src, SecPermission::Admin, &auth).unwrap();
        u2.mutate(dst, SecPermission::ReadOnly, &auth).unwrap();
        e2.mutate(dst, SecPermission::ReadOnly, &auth).unwrap();
        let ctx2 = LogicalIoSecurityContext {
            user: &u2,
            exec: &e2,
        };
        let mut cb_count = 0;
        let res = LogicalIoBoundary::authorize_cross(
            &ctx2,
            src,
            dst,
            CrossOperationClass::CrossMove,
            || {
                cb_count += 1;
                "cross_moved_deny"
            },
        );
        assert_eq!(res, LogicalOutcome::SuppressedNoMutation);
        assert_eq!(cb_count, 0);
    }

    #[test]
    fn test_physical_rw_queue_concrete_adapter() {
        let secid = SecId(20);
        let mut queue = PhysicalRwQueue::new();

        let request1 = PhysicalRwRequest {
            request_id: 100,
            data_type: DataType::UserData,
            issuer_id: 999, // Should be ignored for auth
            placement: PlacementCondition::DirectAccess,
            payload: alloc::vec![1, 2, 3],
            completed: false,
        };

        // Deny context
        let (u, e) = setup_context(secid, SecPermission::Deny, SecPermission::Deny);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };

        let out1 =
            LogicalIoBoundary::enqueue_secured_write(&ctx, secid, request1.clone(), &mut queue);
        assert_eq!(out1, LogicalOutcome::SuppressedNoMutation);

        // Ensure not enqueued
        assert_eq!(queue.process_next(), Ok(None));

        // ReadWrite context
        let (u_rw, e_rw) = setup_context(secid, SecPermission::ReadWrite, SecPermission::ReadWrite);
        let ctx_rw = LogicalIoSecurityContext {
            user: &u_rw,
            exec: &e_rw,
        };

        let out2 = LogicalIoBoundary::enqueue_secured_write(&ctx_rw, secid, request1, &mut queue);
        assert_eq!(out2, LogicalOutcome::Forwarded(Ok(())));

        // Ensure enqueued and pending (not completed)
        assert_eq!(queue.requests().len(), 1);
        assert_eq!(queue.requests()[0].request_id, 100);
        assert!(!queue.requests()[0].completed);
    }
}
