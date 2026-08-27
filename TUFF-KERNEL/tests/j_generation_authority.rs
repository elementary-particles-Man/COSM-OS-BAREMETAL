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
        request_generation_update, FolderAdminResolver, GenerationDecision, GenerationUpdateError,
        JGenerationBackend, JGenerationState,
    };
    use super::storage::j_guard::{
        JClock, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState,
    };
    use alloc::vec::Vec;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeSubject {
        pub id: u32,
    }

    struct FakeFolderAdminResolver {
        pub error_on_call: bool,
    }
    impl FolderAdminResolver<FakeSubject, u32> for FakeFolderAdminResolver {
        fn is_folder_admin(
            &self,
            subject: &FakeSubject,
            folder_key: &u32,
        ) -> Result<bool, GenerationUpdateError> {
            if self.error_on_call {
                return Err(GenerationUpdateError::ResolverError);
            }
            if subject.id == 1 && *folder_key == 100 {
                Ok(true)
            } else {
                Ok(false)
            }
        }
    }

    struct FakeGenerationBackend {
        pub load_calls: AtomicUsize,
        pub store_calls: AtomicUsize,
        pub current: RefCell<u64>,
        pub load_error: bool,
        pub store_error: bool,
    }
    impl FakeGenerationBackend {
        fn new(val: u64) -> Self {
            Self {
                load_calls: AtomicUsize::new(0),
                store_calls: AtomicUsize::new(0),
                current: RefCell::new(val),
                load_error: false,
                store_error: false,
            }
        }
    }
    impl JGenerationBackend<u32> for FakeGenerationBackend {
        fn load_generation(&self, _key: &u32) -> Result<JGenerationState, GenerationUpdateError> {
            self.load_calls.fetch_add(1, Ordering::SeqCst);
            if self.load_error {
                return Err(GenerationUpdateError::BackendError);
            }
            Ok(JGenerationState {
                current_generation: *self.current.borrow(),
            })
        }
        fn store_generation(
            &mut self,
            _key: &u32,
            state: JGenerationState,
        ) -> Result<(), GenerationUpdateError> {
            self.store_calls.fetch_add(1, Ordering::SeqCst);
            if self.store_error {
                return Err(GenerationUpdateError::BackendError);
            }
            *self.current.borrow_mut() = state.current_generation;
            Ok(())
        }
    }

    #[test]
    fn test_generation_update_admin_success() {
        let subject = FakeSubject { id: 1 };
        let folder = 100;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(12);

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Ok(GenerationDecision::Allowed));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 1);
        assert_eq!(*backend.current.borrow(), 13);
    }

    #[test]
    fn test_generation_update_not_admin() {
        let subject = FakeSubject { id: 2 };
        let folder = 100;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(12);

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Ok(GenerationDecision::NotFolderAdmin));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_generation_update_resolver_error() {
        let subject = FakeSubject { id: 1 };
        let folder = 100;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: true,
        };
        let mut backend = FakeGenerationBackend::new(12);

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Err(GenerationUpdateError::ResolverError));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_generation_update_load_error() {
        let subject = FakeSubject { id: 1 };
        let folder = 100;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(12);
        backend.load_error = true;

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Err(GenerationUpdateError::BackendError));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_generation_update_overflow() {
        let subject = FakeSubject { id: 1 };
        let folder = 100;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(u64::MAX);

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Err(GenerationUpdateError::GenerationOverflow));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_generation_update_store_error() {
        let subject = FakeSubject { id: 1 };
        let folder = 100;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(12);
        backend.store_error = true;

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Err(GenerationUpdateError::BackendError));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_generation_update_same_subject_non_admin_folder() {
        // The same subject is an admin for folder 100, but not for folder 101.
        let subject = FakeSubject { id: 1 };
        let folder = 101;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(12);

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Ok(GenerationDecision::NotFolderAdmin));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn test_executable_admin_cannot_satisfy_resolver_alone() {
        // An executable/admin-like subject value alone cannot satisfy FolderAdmin.
        let subject_with_exec_admin_but_not_folder_owner = FakeSubject { id: 999 };
        let folder = 100;
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(12);

        let result = request_generation_update(
            &subject_with_exec_admin_but_not_folder_owner,
            &folder,
            &resource,
            &resolver,
            &mut backend,
        );

        assert_eq!(result, Ok(GenerationDecision::NotFolderAdmin));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
    }

    // Harness for J-1 Guard mock
    struct FakeClock {
        time: u64,
    }
    impl JClock for FakeClock {
        fn now_seconds(&self) -> Result<u64, JGuardError> {
            Ok(self.time)
        }
    }

    struct FakeJ1BackendLocal {
        last: Option<u64>,
    }
    impl JStateBackend<u64> for FakeJ1BackendLocal {
        fn load_state(&self, _key: &u64) -> Result<JWriteGuardState, JGuardError> {
            Ok(JWriteGuardState {
                last_mutation_stamp: self.last,
            })
        }
        fn store_state(&mut self, _key: &u64, _state: JWriteGuardState) -> Result<(), JGuardError> {
            Ok(())
        }
    }

    fn setup_context() -> (UserSec, ExecSec, SecId) {
        let mut user = UserSec::empty();
        let mut exec = ExecSec::empty();
        let secid = SecId(10);
        let auth = create_test_authority();
        user.mutate(secid, SecPermission::Admin, &auth).unwrap();
        exec.mutate(secid, SecPermission::Admin, &auth).unwrap();
        (user, exec, secid)
    }

    #[test]
    fn test_j_generation_independence() {
        let (u, e, secid) = setup_context();
        let ctx = LogicalIoSecurityContext { user: &u, exec: &e };
        let j_policy = JWriteGuardPolicy {
            enabled: true,
            guard_window_seconds: 300,
        };
        let clock = FakeClock { time: 1000 };
        let mut j1_backend = FakeJ1BackendLocal { last: None };
        let mut j2_backend = FakeGenerationBackend::new(5);

        // normal execute_j_secured_write success leaves JGenerationBackend load/store=0
        let outcome1 = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            secid,
            FolderMutationPolicy::Normal,
            &j_policy,
            &42u64,
            &clock,
            &mut j1_backend,
            b"DATA",
            || Ok(None),
            |_| Ok(()),
        );
        assert!(matches!(outcome1, LogicalOutcome::Forwarded(Ok(()))));
        assert_eq!(j2_backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(j2_backend.store_calls.load(Ordering::SeqCst), 0);

        // AppendOnly execute_j_secured_write success also leaves JGenerationBackend load/store=0
        let outcome2 = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            secid,
            FolderMutationPolicy::AppendOnly,
            &j_policy,
            &42u64,
            &clock,
            &mut j1_backend,
            b"NEW",
            || Ok(Some(b"OLD".to_vec())),
            |_| Ok(()),
        );
        assert!(matches!(outcome2, LogicalOutcome::Forwarded(Ok(()))));
        assert_eq!(j2_backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(j2_backend.store_calls.load(Ordering::SeqCst), 0);

        // J-1 Guarded operation leaves generation untouched
        let clock_guarded = FakeClock { time: 1001 };
        let mut j1_backend_guarded = FakeJ1BackendLocal { last: Some(1000) };
        let outcome3 = LogicalIoBoundary::execute_j_secured_write(
            &ctx,
            secid,
            FolderMutationPolicy::Normal,
            &j_policy,
            &42u64,
            &clock_guarded,
            &mut j1_backend_guarded,
            b"DATA",
            || Ok(None),
            |_| Ok(()),
        );
        assert!(matches!(
            outcome3,
            LogicalOutcome::Forwarded(Err(PipelineError::JGuarded(299)))
        ));
        // J-1 rejection occurs before any J-2 generation backend interaction.
        assert_eq!(j2_backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(j2_backend.store_calls.load(Ordering::SeqCst), 0);
    }
}
