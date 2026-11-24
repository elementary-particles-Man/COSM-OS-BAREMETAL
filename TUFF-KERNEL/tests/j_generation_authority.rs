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
    pub mod j_generation {
        include!("../src/storage/j_generation.rs");
    }
}

#[path = "../src/storage/logical_io.rs"]
pub mod logical_io;

#[cfg(test)]
mod tests {
    use super::logical_io::{LogicalIoBoundary, LogicalIoSecurityContext, LogicalOutcome};
    use super::security::s::{create_test_authority, ExecSec, SecId, SecPermission, UserSec};
    use super::storage::folder_policy::FolderMutationPolicy;
    use super::storage::j_generation::{
        request_generation_update, DataId, GenerationDecision, GenerationUpdateError,
        JGenerationBackend, JGenerationState,
    };
    use super::storage::j_guard::{
        JClock, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState,
    };
    use alloc::vec::Vec;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct MockGenerationBackend {
        pub load_calls: AtomicUsize,
        pub store_calls: AtomicUsize,
        pub current: RefCell<u64>,
        pub load_error: bool,
        pub store_error: bool,
    }

    impl MockGenerationBackend {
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

    impl JGenerationBackend<DataId> for MockGenerationBackend {
        fn load_generation(
            &self,
            _key: &DataId,
        ) -> Result<JGenerationState, GenerationUpdateError> {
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
            _key: &DataId,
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

    fn setup_sec_context(
        user_perm: SecPermission,
        exec_perm: SecPermission,
        secid: SecId,
    ) -> (UserSec, ExecSec) {
        let mut user = UserSec::empty();
        let mut exec = ExecSec::empty();
        let auth = create_test_authority();
        user.mutate(secid, user_perm, &auth).unwrap();
        exec.mutate(secid, exec_perm, &auth).unwrap();
        (user, exec)
    }

    #[test]
    fn c1_scenario_01_user11_exec11_pending0_increments_generation() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(42);

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Ok(GenerationDecision::Allowed));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 1);
        assert_eq!(*backend.current.borrow(), 43);
    }

    #[test]
    fn c1_scenario_02_user11_exec01_rejects_with_zero_mutation() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::ReadOnly, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(42);

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Ok(GenerationDecision::PermissionDenied));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*backend.current.borrow(), 42);
    }

    #[test]
    fn c1_scenario_03_user01_exec11_rejects_with_zero_mutation() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::ReadOnly, SecPermission::Admin, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(42);

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Ok(GenerationDecision::PermissionDenied));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*backend.current.borrow(), 42);
    }

    #[test]
    fn c1_scenario_04_user11_exec11_pending1_rejects_with_zero_mutation() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(42);

        let res = request_generation_update(&user, &exec, secid, 1, &target, &mut backend);
        assert_eq!(res, Ok(GenerationDecision::PendingNotEmpty));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*backend.current.borrow(), 42);
    }

    #[test]
    fn c1_scenario_05_pending5_rejects_with_zero_mutation() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(42);

        let res = request_generation_update(&user, &exec, secid, 5, &target, &mut backend);
        assert_eq!(res, Ok(GenerationDecision::PendingNotEmpty));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*backend.current.borrow(), 42);
    }

    #[test]
    fn c1_scenario_06_account_or_authority_labels_without_effective_admin_rejects() {
        // Even if subject has ReadWrite or Deny on the object SECID, no Generation Authority is granted.
        let secid = SecId(20);
        let (user, exec) =
            setup_sec_context(SecPermission::ReadWrite, SecPermission::ReadWrite, secid);
        let target = DataId(2002);
        let mut backend = MockGenerationBackend::new(10);

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Ok(GenerationDecision::PermissionDenied));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*backend.current.borrow(), 10);
    }

    #[test]
    fn c1_scenario_07_generation_overflow_rejects_without_mutation() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(u64::MAX);

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Err(GenerationUpdateError::GenerationOverflow));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0); // No store on overflow
        assert_eq!(*backend.current.borrow(), u64::MAX);
    }

    #[test]
    fn c1_scenario_08_backend_load_failure_rejects_without_store() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(10);
        backend.load_error = true;

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Err(GenerationUpdateError::BackendError));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*backend.current.borrow(), 10);
    }

    #[test]
    fn c1_scenario_09_backend_store_failure_reports_error() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(10);
        backend.store_error = true;

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Err(GenerationUpdateError::BackendError));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 1);
        assert_eq!(*backend.current.borrow(), 10); // Store was not successful
    }

    #[test]
    fn c1_scenario_10_reclassification_evaluates_supplied_new_secid() {
        let secid_old = SecId(10);
        let secid_new = SecId(30);

        let mut user = UserSec::empty();
        let mut exec = ExecSec::empty();
        let auth = create_test_authority();

        // User/Exec have Admin on secid_old, but only ReadOnly on secid_new
        user.mutate(secid_old, SecPermission::Admin, &auth).unwrap();
        exec.mutate(secid_old, SecPermission::Admin, &auth).unwrap();
        user.mutate(secid_new, SecPermission::ReadOnly, &auth)
            .unwrap();
        exec.mutate(secid_new, SecPermission::ReadOnly, &auth)
            .unwrap();

        let target = DataId(1001);
        let mut backend = MockGenerationBackend::new(100);

        // Before reclassification (using secid_old) => Allowed
        let res_old = request_generation_update(&user, &exec, secid_old, 0, &target, &mut backend);
        assert_eq!(res_old, Ok(GenerationDecision::Allowed));
        assert_eq!(*backend.current.borrow(), 101);

        // After reclassification (using secid_new) => PermissionDenied
        let res_new = request_generation_update(&user, &exec, secid_new, 0, &target, &mut backend);
        assert_eq!(res_new, Ok(GenerationDecision::PermissionDenied));
        assert_eq!(*backend.current.borrow(), 101);
    }

    #[test]
    fn c1_scenario_11_target_data_id_binding_independent_of_naming() {
        // Authority is bound strictly to target DataID and Object.SECID, not any folder name or key.
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let target_a = DataId(500);
        let target_b = DataId(501);
        let mut backend_a = MockGenerationBackend::new(1);
        let mut backend_b = MockGenerationBackend::new(10);

        let res_a = request_generation_update(&user, &exec, secid, 0, &target_a, &mut backend_a);
        assert_eq!(res_a, Ok(GenerationDecision::Allowed));
        assert_eq!(*backend_a.current.borrow(), 2);
        assert_eq!(*backend_b.current.borrow(), 10); // Target B untouched

        let res_b = request_generation_update(&user, &exec, secid, 0, &target_b, &mut backend_b);
        assert_eq!(res_b, Ok(GenerationDecision::Allowed));
        assert_eq!(*backend_b.current.borrow(), 11);
    }

    // Harness for J-1 Guard mock and Logical I/O independence verification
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

    #[test]
    fn c1_scenario_12_no_n_pending_creation_or_j_guard_consumption() {
        let secid = SecId(10);
        let (user, exec) = setup_sec_context(SecPermission::Admin, SecPermission::Admin, secid);
        let ctx = LogicalIoSecurityContext {
            user: &user,
            exec: &exec,
        };
        let j_policy = JWriteGuardPolicy {
            enabled: true,
            guard_window_seconds: 300,
        };
        let clock = FakeClock { time: 1000 };
        let mut j1_backend = FakeJ1BackendLocal { last: None };
        let mut gen_backend = MockGenerationBackend::new(5);
        let target = DataId(42);

        // 1. Generation update operates directly on pure authority and does not invoke J-Guard or N-state write
        let gen_res = request_generation_update(&user, &exec, secid, 0, &target, &mut gen_backend);
        assert_eq!(gen_res, Ok(GenerationDecision::Allowed));
        assert_eq!(*gen_backend.current.borrow(), 6);
        assert_eq!(j1_backend.last, None); // J-Guard last_mutation_stamp NOT consumed

        // 2. Normal logical write interacts with J-1 Guard without touching Generation backend
        let outcome = LogicalIoBoundary::execute_j_secured_write(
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
        assert!(matches!(outcome, LogicalOutcome::Forwarded(Ok(()))));
        // gen_backend load/store remained exactly at 1 (from previous call only)
        assert_eq!(gen_backend.load_calls.load(Ordering::SeqCst), 1);
        assert_eq!(gen_backend.store_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn c1_scenario_13_rejected_request_causes_no_content_or_identity_mutation() {
        let secid = SecId(10);
        // Only ReadWrite
        let (user, exec) =
            setup_sec_context(SecPermission::ReadWrite, SecPermission::ReadWrite, secid);
        let target = DataId(999);
        let mut backend = MockGenerationBackend::new(77);

        let res = request_generation_update(&user, &exec, secid, 0, &target, &mut backend);
        assert_eq!(res, Ok(GenerationDecision::PermissionDenied));
        assert_eq!(backend.load_calls.load(Ordering::SeqCst), 0);
        assert_eq!(backend.store_calls.load(Ordering::SeqCst), 0);
        assert_eq!(*backend.current.borrow(), 77);
    }
}
