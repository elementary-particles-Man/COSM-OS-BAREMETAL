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
    pub mod physical_rw_queue {
        include!("../src/storage/physical_rw_queue.rs");
    }
    pub mod folder_policy {
        include!("../src/storage/folder_policy.rs");
    }
    pub mod j_guard {
        include!("../src/storage/j_guard.rs");
    }
    pub mod j_generation {
        include!("../src/storage/j_generation.rs");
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
    use super::storage::j_generation::{
        request_generation_update, GenerationDecision, GenerationUpdateError, JGenerationBackend,
        JGenerationState,
    };
    use super::storage::j_guard::{
        JClock, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState,
    };
    use alloc::vec::Vec;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeGenerationBackend {
        load_calls: AtomicUsize,
        store_calls: AtomicUsize,
        state: RefCell<JGenerationState>,
        load_error: bool,
        store_error: bool,
    }
    impl FakeGenerationBackend {
        fn new(state: JGenerationState) -> Self {
            Self {
                load_calls: AtomicUsize::new(0),
                store_calls: AtomicUsize::new(0),
                state: RefCell::new(state),
                load_error: false,
                store_error: false,
            }
        }
    }
    impl JGenerationBackend<u64> for FakeGenerationBackend {
        fn load_generation(&self, _: &u64) -> Result<JGenerationState, GenerationUpdateError> {
            self.load_calls.fetch_add(1, Ordering::SeqCst);
            if self.load_error {
                return Err(GenerationUpdateError::BackendError);
            }
            Ok(*self.state.borrow())
        }
        fn store_generation(
            &mut self,
            _: &u64,
            state: JGenerationState,
        ) -> Result<(), GenerationUpdateError> {
            self.store_calls.fetch_add(1, Ordering::SeqCst);
            if self.store_error {
                return Err(GenerationUpdateError::BackendError);
            }
            *self.state.borrow_mut() = state;
            Ok(())
        }
    }
    fn sec_pair(up: SecPermission, ep: SecPermission, secid: SecId) -> (UserSec, ExecSec) {
        let auth = create_test_authority();
        let mut user = UserSec::empty();
        let mut exec = ExecSec::empty();
        user.mutate(secid, up, &auth).unwrap();
        exec.mutate(secid, ep, &auth).unwrap();
        (user, exec)
    }
    fn state(secid: SecId, pending: u8, generation: u64) -> JGenerationState {
        JGenerationState {
            current_generation: generation,
            object_secid: secid,
            pending_count: pending,
        }
    }

    #[test]
    fn admin_admin_pending_zero_increments_only_generation() {
        let (user, exec) = sec_pair(SecPermission::Admin, SecPermission::Admin, SecId(0));
        let mut backend = FakeGenerationBackend::new(state(SecId(0), 0, 12));
        assert_eq!(
            request_generation_update(&user, &exec, &7, &mut backend),
            Ok(GenerationDecision::Allowed)
        );
        assert_eq!(*backend.state.borrow(), state(SecId(0), 0, 13));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn all_permission_pairs_allow_only_admin_admin() {
        let perms = [
            SecPermission::Deny,
            SecPermission::ReadOnly,
            SecPermission::ReadWrite,
            SecPermission::Admin,
        ];
        for up in perms {
            for ep in perms {
                let (user, exec) = sec_pair(up, ep, SecId(255));
                let mut backend = FakeGenerationBackend::new(state(SecId(255), 0, 1));
                let result = request_generation_update(&user, &exec, &7, &mut backend);
                if up == SecPermission::Admin && ep == SecPermission::Admin {
                    assert_eq!(result, Ok(GenerationDecision::Allowed));
                } else {
                    assert_eq!(result, Ok(GenerationDecision::NotAdmin));
                }
            }
        }
    }

    #[test]
    fn permission_from_another_secid_does_not_authorize_object() {
        let (user, exec) = sec_pair(SecPermission::Admin, SecPermission::Admin, SecId(1));
        let mut backend = FakeGenerationBackend::new(state(SecId(2), 0, 1));
        assert_eq!(
            request_generation_update(&user, &exec, &7, &mut backend),
            Ok(GenerationDecision::NotAdmin)
        );
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn pending_values_are_rejected_without_store() {
        let (user, exec) = sec_pair(SecPermission::Admin, SecPermission::Admin, SecId(10));
        for pending in 1..=5 {
            let mut backend = FakeGenerationBackend::new(state(SecId(10), pending, 1));
            assert_eq!(
                request_generation_update(&user, &exec, &7, &mut backend),
                Ok(GenerationDecision::PendingExists)
            );
            assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        }
        let mut backend = FakeGenerationBackend::new(state(SecId(10), 6, 1));
        assert_eq!(
            request_generation_update(&user, &exec, &7, &mut backend),
            Err(GenerationUpdateError::InvalidPendingCount)
        );
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn overflow_and_backend_errors_never_allow_or_store() {
        let (user, exec) = sec_pair(SecPermission::Admin, SecPermission::Admin, SecId(10));
        let mut overflow = FakeGenerationBackend::new(state(SecId(10), 0, u64::MAX));
        assert_eq!(
            request_generation_update(&user, &exec, &7, &mut overflow),
            Err(GenerationUpdateError::GenerationOverflow)
        );
        assert_eq!(overflow.store_calls.load(Ordering::SeqCst), 0);
        let mut load = FakeGenerationBackend::new(state(SecId(10), 0, 1));
        load.load_error = true;
        assert_eq!(
            request_generation_update(&user, &exec, &7, &mut load),
            Err(GenerationUpdateError::BackendError)
        );
        let mut store = FakeGenerationBackend::new(state(SecId(10), 0, 1));
        store.store_error = true;
        assert_eq!(
            request_generation_update(&user, &exec, &7, &mut store),
            Err(GenerationUpdateError::BackendError)
        );
    }

    struct FakeClock {
        time: u64,
    }
    impl JClock for FakeClock {
        fn now_seconds(&self) -> Result<u64, JGuardError> {
            Ok(self.time)
        }
    }
    struct FakeJ1Backend {
        last: Option<u64>,
    }
    impl JStateBackend<u64> for FakeJ1Backend {
        fn load_state(&self, _: &u64) -> Result<JWriteGuardState, JGuardError> {
            Ok(JWriteGuardState {
                last_mutation_stamp: self.last,
            })
        }
        fn store_state(&mut self, _: &u64, _: JWriteGuardState) -> Result<(), JGuardError> {
            Ok(())
        }
    }

    #[test]
    fn content_write_and_j_guard_do_not_change_generation() {
        let (user, exec) = sec_pair(SecPermission::Admin, SecPermission::Admin, SecId(10));
        let ctx = LogicalIoSecurityContext {
            user: &user,
            exec: &exec,
        };
        let policy = JWriteGuardPolicy {
            enabled: true,
            guard_window_seconds: 300,
        };
        let mut j1 = FakeJ1Backend { last: None };
        let mut j2 = FakeGenerationBackend::new(state(SecId(10), 0, 5));
        let outcome = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            SecId(10),
            FolderMutationPolicy::Normal,
            &policy,
            &42,
            &FakeClock { time: 1000 },
            &mut j1,
            b"DATA",
            || Ok(None),
            |_| Ok(()),
        );
        assert!(matches!(outcome, LogicalOutcome::Forwarded(Ok(()))));
        assert_eq!(j2.load_calls.load(Ordering::SeqCst), 0);
        let guarded = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            SecId(10),
            FolderMutationPolicy::Normal,
            &policy,
            &42,
            &FakeClock { time: 1001 },
            &mut FakeJ1Backend { last: Some(1000) },
            b"DATA",
            || Ok(None),
            |_| Ok(()),
        );
        assert!(matches!(
            guarded,
            LogicalOutcome::Forwarded(Err(PipelineError::JGuarded(299)))
        ));
        assert_eq!(*j2.state.borrow(), state(SecId(10), 0, 5));
    }
}
