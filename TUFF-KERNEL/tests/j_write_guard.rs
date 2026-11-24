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
    use super::logical_io::{
        LogicalIoBoundary, LogicalIoSecurityContext, LogicalOutcome, PipelineError,
    };
    use super::security::s::{create_test_authority, ExecSec, SecId, SecPermission, UserSec};
    use super::storage::folder_policy::FolderMutationPolicy;
    use super::storage::j_guard::{
        JClock, JDecision, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState,
        LogicalMutationClass, DEFAULT_J_GUARD_SECONDS,
    };
    use alloc::vec::Vec;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;

    struct FakeClock {
        pub current_time: AtomicU64,
        pub calls: AtomicUsize,
    }
    impl FakeClock {
        fn new(time: u64) -> Self {
            Self {
                current_time: AtomicU64::new(time),
                calls: AtomicUsize::new(0),
            }
        }
    }
    impl JClock for FakeClock {
        fn now_seconds(&self) -> Result<u64, JGuardError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.current_time.load(Ordering::SeqCst))
        }
    }

    struct FakeBackend {
        pub load_calls: AtomicUsize,
        pub store_calls: AtomicUsize,
        pub state: RefCell<JWriteGuardState>,
        pub store_should_fail: bool,
    }
    impl FakeBackend {
        fn new(state: JWriteGuardState) -> Self {
            Self {
                load_calls: AtomicUsize::new(0),
                store_calls: AtomicUsize::new(0),
                state: RefCell::new(state),
                store_should_fail: false,
            }
        }
    }
    impl JStateBackend<u64> for FakeBackend {
        fn load_state(&self, _key: &u64) -> Result<JWriteGuardState, JGuardError> {
            self.load_calls.fetch_add(1, Ordering::SeqCst);
            Ok(*self.state.borrow())
        }
        fn store_state(&mut self, _key: &u64, state: JWriteGuardState) -> Result<(), JGuardError> {
            self.store_calls.fetch_add(1, Ordering::SeqCst);
            if self.store_should_fail {
                return Err(JGuardError::BackendError);
            }
            *self.state.borrow_mut() = state;
            Ok(())
        }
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
    fn test_j_pure_decision() {
        // default guard window == 300
        assert_eq!(DEFAULT_J_GUARD_SECONDS, 300);

        let mut policy = JWriteGuardPolicy {
            enabled: false,
            guard_window_seconds: 300,
        };
        let state_empty = JWriteGuardState {
            last_mutation_stamp: None,
        };
        let state_1000 = JWriteGuardState {
            last_mutation_stamp: Some(1000),
        };

        // J disabledは常にAllow
        assert_eq!(
            policy.evaluate_guard(100, &state_empty),
            Ok(JDecision::Allow)
        );
        assert_eq!(
            policy.evaluate_guard(1100, &state_1000),
            Ok(JDecision::Allow)
        );

        // enabled + no history => Allow
        policy.enabled = true;
        assert_eq!(
            policy.evaluate_guard(100, &state_empty),
            Ok(JDecision::Allow)
        );

        // last=1000, now=1299, window=300 => Guarded remaining=1
        assert_eq!(
            policy.evaluate_guard(1299, &state_1000),
            Ok(JDecision::Guarded {
                remaining_seconds: 1
            })
        );

        // last=1000, now=1300 => Allow
        assert_eq!(
            policy.evaluate_guard(1300, &state_1000),
            Ok(JDecision::Allow)
        );

        // last=1000, now=1400 => Allow
        assert_eq!(
            policy.evaluate_guard(1400, &state_1000),
            Ok(JDecision::Allow)
        );

        // now < last => Error
        assert_eq!(
            policy.evaluate_guard(999, &state_1000),
            Err(JGuardError::ClockRegression)
        );
    }

    #[test]
    fn test_j_pipeline_denials() {
        // S Deny / ReadOnly write => J backend load=0, clock=0, downstream=0
        for perm in [SecPermission::Deny, SecPermission::ReadOnly] {
            let (u, e, secid) = setup_context(perm);
            let ctx = LogicalIoSecurityContext { user: &u, exec: &e };

            let j_policy = JWriteGuardPolicy {
                enabled: true,
                guard_window_seconds: 300,
            };
            let clock = FakeClock::new(2000);
            let mut backend = FakeBackend::new(JWriteGuardState {
                last_mutation_stamp: Some(1000),
            });
            let mut downstream_calls = 0;

            let outcome = LogicalIoBoundary::execute_j_secured_write(
                &ctx,
                secid,
                FolderMutationPolicy::Normal,
                &j_policy,
                &42u64,
                &clock,
                &mut backend,
                b"DATA",
                || Ok(None),
                |_| {
                    downstream_calls += 1;
                    Ok(())
                },
            );

            assert_eq!(outcome, LogicalOutcome::SuppressedNoMutation);
            assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
            assert_eq!(clock.calls.load(Ordering::SeqCst), 0);
            assert_eq!(downstream_calls, 0);
        }
    }

    #[test]
    fn test_j_allow_append_only_order() {
        let (u, e, secid) = setup_context(SecPermission::Admin);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };

        let j_policy = JWriteGuardPolicy {
            enabled: true,
            guard_window_seconds: 300,
        };
        let clock = FakeClock::new(1300); // exactly 300 elapsed
        let mut backend = FakeBackend::new(JWriteGuardState {
            last_mutation_stamp: Some(1000),
        });

        let mut reader_called = false;
        let mut downstream_called = false;

        // S Allow + AppendOnly => policy current read/transformの後にJ判定される
        // This is proven if read is called, downstream is called, and clock/backend are called exactly 1.
        let outcome = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            secid,
            FolderMutationPolicy::AppendOnly,
            &j_policy,
            &42u64,
            &clock,
            &mut backend,
            b"DEF",
            || {
                reader_called = true;
                Ok(Some(b"ABC".to_vec()))
            },
            |data| {
                assert_eq!(data, b"ABCDEF");
                downstream_called = true;
                Ok(())
            },
        );

        assert!(matches!(outcome, LogicalOutcome::Forwarded(Ok(()))));
        assert!(reader_called);
        assert!(downstream_called);
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(clock.calls.load(Ordering::SeqCst), 1);
        // J Allow + downstream success => store_state=1
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_j_guarded() {
        let (u, e, secid) = setup_context(SecPermission::Admin);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };

        let j_policy = JWriteGuardPolicy {
            enabled: true,
            guard_window_seconds: 300,
        };
        let clock = FakeClock::new(1299); // remaining 1
        let mut backend = FakeBackend::new(JWriteGuardState {
            last_mutation_stamp: Some(1000),
        });

        let mut downstream_called = false;
        let outcome = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            secid,
            FolderMutationPolicy::Normal,
            &j_policy,
            &42u64,
            &clock,
            &mut backend,
            b"DEF",
            || Ok(None),
            |_| {
                downstream_called = true;
                Ok(())
            },
        );

        // J Guarded => downstream=0, PipelineError::JGuarded
        assert!(matches!(
            outcome,
            LogicalOutcome::Forwarded(Err(PipelineError::JGuarded(1)))
        ));
        assert!(!downstream_called);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_j_downstream_failure() {
        let (u, e, secid) = setup_context(SecPermission::Admin);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };

        let j_policy = JWriteGuardPolicy {
            enabled: true,
            guard_window_seconds: 300,
        };
        let clock = FakeClock::new(1500);
        let mut backend = FakeBackend::new(JWriteGuardState {
            last_mutation_stamp: Some(1000),
        });

        let mut downstream_called = false;
        let outcome = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            secid,
            FolderMutationPolicy::Normal,
            &j_policy,
            &42u64,
            &clock,
            &mut backend,
            b"DEF",
            || Ok(None),
            |_| {
                downstream_called = true;
                Err(())
            },
        );

        // J Allow + downstream failure => store_state=0
        assert!(matches!(
            outcome,
            LogicalOutcome::Forwarded(Err(PipelineError::DownstreamFailed))
        ));
        assert!(downstream_called);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_j_store_failure() {
        let (u, e, secid) = setup_context(SecPermission::Admin);
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };

        let j_policy = JWriteGuardPolicy {
            enabled: true,
            guard_window_seconds: 300,
        };
        let clock = FakeClock::new(1500);
        let mut backend = FakeBackend::new(JWriteGuardState {
            last_mutation_stamp: Some(1000),
        });
        backend.store_should_fail = true;

        let mut downstream_called = false;
        let outcome = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            secid,
            FolderMutationPolicy::Normal,
            &j_policy,
            &42u64,
            &clock,
            &mut backend,
            b"DEF",
            || Ok(None),
            |_| {
                downstream_called = true;
                Ok(())
            },
        );

        // J store failureは明示的pipeline error
        assert!(matches!(
            outcome,
            LogicalOutcome::Forwarded(Err(PipelineError::JStoreFailed(JGuardError::BackendError)))
        ));
        assert!(downstream_called);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 1);
    }
}
