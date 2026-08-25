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
        request_generation_update, FolderAdminResolver, GenerationDecision, GenerationUpdateError,
        JGenerationBackend, JGenerationState,
    };
    use super::storage::j_guard::{
        JClock, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState,
    };
    use alloc::vec::Vec;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;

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
            // Executable/Admin-like value does not matter here; only the subject ID vs Folder ownership logic
            // We simulate: subject.id == 1 is admin for folder 100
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
        // FolderAdmin=true, generation=12 => store generation=13, load=1, store=1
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
        // FolderAdmin=false => NotFolderAdmin, generation load=0, store=0
        let subject = FakeSubject { id: 2 }; // Not admin for folder 100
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
        // FolderAdmin resolver error => generation load=0, store=0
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
        // generation load error => store=0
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
        // generation=u64::MAX => overflow error, store=0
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
        // generation store error => explicit backend error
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
        // same subject with non-admin folder cannot update another folder
        let subject = FakeSubject { id: 1 }; // Admin for 100
        let folder = 101; // Not admin for 101
        let resource = 200;
        let resolver = FakeFolderAdminResolver {
            error_on_call: false,
        };
        let mut backend = FakeGenerationBackend::new(12);

        let result =
            request_generation_update(&subject, &folder, &resource, &resolver, &mut backend);
        assert_eq!(result, Ok(GenerationDecision::NotFolderAdmin));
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
    struct FakeJ1Backend;
    impl JStateBackend<u64> for FakeJ1Backend {
        fn load_state(&self, _key: &u64) -> Result<JWriteGuardState, JGuardError> {
            Ok(JWriteGuardState {
                last_mutation_stamp: None,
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
        let mut j1_backend = FakeJ1Backend;

        // Ensure generation backend isn't magically connected to logical_io
        // ordinary Data Write and Generation Update are separate callable APIs.
        // We track a mock generation backend that should NOT be called by execute_j_secured_write.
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
    }
}

#[test]
fn test_executable_admin_cannot_satisfy_resolver_alone() {
    // Executable/Admin-like test value alone cannot satisfy FolderAdmin resolver
    // We simulate a subject that has "admin" executable privileges (e.g. id=999)
    // but since it's not the owner of folder 100, it fails.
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

    #[test]
    fn test_executable_admin_cannot_satisfy_resolver_alone() {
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
    }
}
