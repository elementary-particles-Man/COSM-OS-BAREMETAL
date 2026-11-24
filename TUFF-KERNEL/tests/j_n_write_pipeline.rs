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
}

#[path = "../src/storage/logical_io.rs"]
pub mod logical_io;

use alloc::vec::Vec;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use logical_io::{
    JNWritePipelineError, LogicalIoBoundary, LogicalIoSecurityContext, LogicalOutcome,
};
use security::s::{create_test_authority, ExecSec, SecId, SecPermission, UserSec};
use storage::folder_policy::FolderMutationPolicy;
use storage::j_guard::{JClock, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState};
use storage::n_state::{NCrPolicy, NFactor, NState, NStateBackend, PendingMax};

fn context(permission: SecPermission) -> (UserSec, ExecSec, SecId) {
    let mut user = UserSec::empty();
    let mut exec = ExecSec::empty();
    let secid = SecId(10);
    let authority = create_test_authority();
    user.mutate(secid, permission, &authority).unwrap();
    exec.mutate(secid, permission, &authority).unwrap();
    (user, exec, secid)
}

fn j_policy() -> JWriteGuardPolicy {
    JWriteGuardPolicy {
        enabled: true,
        guard_window_seconds: 300,
    }
}

fn n_policy(max: u8) -> NCrPolicy {
    NCrPolicy {
        factor: NFactor::N1,
        pending_max: PendingMax::new(max).unwrap(),
    }
}

struct FakeClock {
    current: Result<u64, JGuardError>,
    calls: Cell<usize>,
    events: Option<Rc<RefCell<Vec<&'static str>>>>,
}

impl JClock for FakeClock {
    fn now_seconds(&self) -> Result<u64, JGuardError> {
        self.calls.set(self.calls.get() + 1);
        if let Some(events) = &self.events {
            events.borrow_mut().push("clock");
        }
        self.current
    }
}

struct FakeJBackend {
    state: RefCell<JWriteGuardState>,
    load_calls: Cell<usize>,
    store_calls: Cell<usize>,
    load_error: bool,
    store_error: bool,
    events: Option<Rc<RefCell<Vec<&'static str>>>>,
}

impl JStateBackend<u64> for FakeJBackend {
    fn load_state(&self, _key: &u64) -> Result<JWriteGuardState, JGuardError> {
        self.load_calls.set(self.load_calls.get() + 1);
        if let Some(events) = &self.events {
            events.borrow_mut().push("j_load");
        }
        if self.load_error {
            Err(JGuardError::BackendError)
        } else {
            Ok(*self.state.borrow())
        }
    }

    fn store_state(&mut self, _key: &u64, state: JWriteGuardState) -> Result<(), JGuardError> {
        self.store_calls.set(self.store_calls.get() + 1);
        if let Some(events) = &self.events {
            events.borrow_mut().push("j_store");
        }
        if self.store_error {
            Err(JGuardError::BackendError)
        } else {
            *self.state.borrow_mut() = state;
            Ok(())
        }
    }
}

struct FakeNBackend {
    state: RefCell<NState<u32>>,
    load_calls: Cell<usize>,
    store_calls: Cell<usize>,
    load_error: bool,
    store_error: bool,
    events: Option<Rc<RefCell<Vec<&'static str>>>>,
}

impl NStateBackend<u64, u32> for FakeNBackend {
    type Error = &'static str;

    fn load_state(&self, _key: &u64) -> Result<NState<u32>, Self::Error> {
        self.load_calls.set(self.load_calls.get() + 1);
        if let Some(events) = &self.events {
            events.borrow_mut().push("n_load");
        }
        if self.load_error {
            Err("n_load")
        } else {
            Ok(self.state.borrow().clone())
        }
    }

    fn store_state(&mut self, _key: &u64, state: &NState<u32>) -> Result<(), Self::Error> {
        self.store_calls.set(self.store_calls.get() + 1);
        if let Some(events) = &self.events {
            events.borrow_mut().push("n_store");
        }
        if self.store_error {
            Err("n_store")
        } else {
            *self.state.borrow_mut() = state.clone();
            Ok(())
        }
    }
}

fn empty_j_backend() -> FakeJBackend {
    FakeJBackend {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        load_calls: Cell::new(0),
        store_calls: Cell::new(0),
        load_error: false,
        store_error: false,
        events: None,
    }
}

fn n_backend(state: NState<u32>) -> FakeNBackend {
    FakeNBackend {
        state: RefCell::new(state),
        load_calls: Cell::new(0),
        store_calls: Cell::new(0),
        load_error: false,
        store_error: false,
        events: None,
    }
}

fn filled_n_state() -> NState<u32> {
    let mut state = NState::new(1);
    for candidate in 1..=5 {
        state
            .append_verified_pending(candidate, n_policy(5))
            .unwrap();
    }
    state
}

fn run_write(
    permission: SecPermission,
    folder_policy: FolderMutationPolicy,
    j_state: JWriteGuardState,
    n_state: NState<u32>,
    n_policy: NCrPolicy,
    clock_time: u64,
    j_backend: &mut FakeJBackend,
    n_backend: &mut FakeNBackend,
    incoming: &[u8],
    read_current: impl FnOnce() -> Result<Option<Vec<u8>>, ()>,
    write_verified_candidate: impl FnOnce(Vec<u8>) -> Result<u32, ()>,
) -> LogicalOutcome<Result<(), JNWritePipelineError<u32, &'static str>>> {
    j_backend.state = RefCell::new(j_state);
    n_backend.state = RefCell::new(n_state);
    let (user, exec, secid) = context(permission);
    let ctx = LogicalIoSecurityContext {
        user: &user,
        exec: &exec,
    };
    let clock = FakeClock {
        current: Ok(clock_time),
        calls: Cell::new(0),
        events: None,
    };
    LogicalIoBoundary::execute_j_n_secured_write(
        &ctx,
        secid,
        folder_policy,
        &j_policy(),
        &42,
        n_policy,
        &42,
        &clock,
        j_backend,
        n_backend,
        incoming,
        read_current,
        write_verified_candidate,
    )
}

#[test]
fn s_denied_stops_everything() {
    for permission in [SecPermission::Deny, SecPermission::ReadOnly] {
        let mut j_backend = empty_j_backend();
        let mut n_backend = n_backend(NState::new(1));
        let read_calls = Cell::new(0);
        let downstream_calls = Cell::new(0);
        let outcome = run_write(
            permission,
            FolderMutationPolicy::Normal,
            JWriteGuardState {
                last_mutation_stamp: None,
            },
            NState::new(1),
            n_policy(5),
            1000,
            &mut j_backend,
            &mut n_backend,
            b"DATA",
            || {
                read_calls.set(read_calls.get() + 1);
                Ok(None)
            },
            |_| {
                downstream_calls.set(downstream_calls.get() + 1);
                Ok(7)
            },
        );
        assert_eq!(outcome, LogicalOutcome::SuppressedNoMutation);
        assert_eq!(read_calls.get(), 0);
        assert_eq!(j_backend.load_calls.get(), 0);
        assert_eq!(n_backend.load_calls.get(), 0);
        assert_eq!(downstream_calls.get(), 0);
        assert_eq!(n_backend.store_calls.get(), 0);
        assert_eq!(j_backend.store_calls.get(), 0);
    }
}

#[test]
fn append_only_produces_one_full_logical_candidate() {
    let mut j_backend = empty_j_backend();
    let mut n_backend = n_backend(NState::new(1));
    let payload = Rc::new(RefCell::new(Vec::new()));
    let payload_for_write = payload.clone();
    let outcome = run_write(
        SecPermission::Admin,
        FolderMutationPolicy::AppendOnly,
        JWriteGuardState {
            last_mutation_stamp: None,
        },
        NState::new(1),
        n_policy(5),
        1000,
        &mut j_backend,
        &mut n_backend,
        b"DEF",
        || Ok(Some(b"ABC".to_vec())),
        move |candidate| {
            *payload_for_write.borrow_mut() = candidate;
            Ok(777)
        },
    );
    assert_eq!(outcome, LogicalOutcome::Forwarded(Ok(())));
    assert_eq!(&*payload.borrow(), b"ABCDEF");
    assert_eq!(n_backend.state.borrow().pending(), &[777]);
}

#[test]
fn j_guarded_stops_before_n() {
    let mut j_backend = empty_j_backend();
    let mut n_backend = n_backend(NState::new(1));
    let downstream_calls = Cell::new(0);
    let outcome = run_write(
        SecPermission::Admin,
        FolderMutationPolicy::Normal,
        JWriteGuardState {
            last_mutation_stamp: Some(1000),
        },
        NState::new(1),
        n_policy(5),
        1001,
        &mut j_backend,
        &mut n_backend,
        b"DATA",
        || Ok(None),
        |_| {
            downstream_calls.set(downstream_calls.get() + 1);
            Ok(1)
        },
    );
    assert_eq!(
        outcome,
        LogicalOutcome::Forwarded(Err(JNWritePipelineError::JGuarded(299)))
    );
    assert_eq!(n_backend.load_calls.get(), 0);
    assert_eq!(n_backend.store_calls.get(), 0);
    assert_eq!(downstream_calls.get(), 0);
    assert_eq!(j_backend.store_calls.get(), 0);
}

#[test]
fn n_cr_required_stops_before_downstream() {
    let mut j_backend = empty_j_backend();
    let mut n_backend = n_backend(filled_n_state());
    let downstream_calls = Cell::new(0);
    let outcome = run_write(
        SecPermission::Admin,
        FolderMutationPolicy::Normal,
        JWriteGuardState {
            last_mutation_stamp: None,
        },
        filled_n_state(),
        n_policy(5),
        1000,
        &mut j_backend,
        &mut n_backend,
        b"DATA",
        || Ok(None),
        |_| {
            downstream_calls.set(downstream_calls.get() + 1);
            Ok(1)
        },
    );
    assert_eq!(
        outcome,
        LogicalOutcome::Forwarded(Err(JNWritePipelineError::NCrRequired))
    );
    assert_eq!(n_backend.load_calls.get(), 1);
    assert_eq!(n_backend.store_calls.get(), 0);
    assert_eq!(j_backend.store_calls.get(), 0);
    assert_eq!(downstream_calls.get(), 0);
}

#[test]
fn downstream_failure_stores_neither_n_nor_j() {
    let mut j_backend = empty_j_backend();
    let mut n_backend = n_backend(NState::new(1));
    let outcome = run_write(
        SecPermission::Admin,
        FolderMutationPolicy::Normal,
        JWriteGuardState {
            last_mutation_stamp: None,
        },
        NState::new(1),
        n_policy(5),
        1000,
        &mut j_backend,
        &mut n_backend,
        b"DATA",
        || Ok(None),
        |_| Err(()),
    );
    assert_eq!(
        outcome,
        LogicalOutcome::Forwarded(Err(JNWritePipelineError::DownstreamFailed))
    );
    assert_eq!(n_backend.store_calls.get(), 0);
    assert_eq!(j_backend.store_calls.get(), 0);
    assert!(n_backend.state.borrow().pending().is_empty());
}

#[test]
fn success_registers_pending_then_updates_j() {
    let mut j_backend = empty_j_backend();
    let mut n_backend = n_backend(NState::new(1));
    let outcome = run_write(
        SecPermission::Admin,
        FolderMutationPolicy::Normal,
        JWriteGuardState {
            last_mutation_stamp: None,
        },
        NState::new(1),
        n_policy(5),
        1234,
        &mut j_backend,
        &mut n_backend,
        b"DATA",
        || Ok(None),
        |_| Ok(777),
    );
    assert_eq!(outcome, LogicalOutcome::Forwarded(Ok(())));
    assert_eq!(n_backend.state.borrow().pending(), &[777]);
    assert_eq!(n_backend.store_calls.get(), 1);
    assert_eq!(j_backend.state.borrow().last_mutation_stamp, Some(1234));
    assert_eq!(j_backend.store_calls.get(), 1);
}

#[test]
fn n_store_failure_stops_before_j_store() {
    let mut j_backend = empty_j_backend();
    let mut n_backend = n_backend(NState::new(1));
    n_backend.store_error = true;
    let outcome = run_write(
        SecPermission::Admin,
        FolderMutationPolicy::Normal,
        JWriteGuardState {
            last_mutation_stamp: None,
        },
        NState::new(1),
        n_policy(5),
        1000,
        &mut j_backend,
        &mut n_backend,
        b"DATA",
        || Ok(None),
        |_| Ok(777),
    );
    assert_eq!(
        outcome,
        LogicalOutcome::Forwarded(Err(JNWritePipelineError::NStoreFailed {
            error: "n_store",
            candidate: 777,
        }))
    );
    assert_eq!(n_backend.store_calls.get(), 1);
    assert_eq!(j_backend.store_calls.get(), 0);
}

#[test]
fn j_store_failure_reports_n_already_registered() {
    let mut j_backend = empty_j_backend();
    j_backend.store_error = true;
    let mut n_backend = n_backend(NState::new(1));
    let outcome = run_write(
        SecPermission::Admin,
        FolderMutationPolicy::Normal,
        JWriteGuardState {
            last_mutation_stamp: None,
        },
        NState::new(1),
        n_policy(5),
        1000,
        &mut j_backend,
        &mut n_backend,
        b"DATA",
        || Ok(None),
        |_| Ok(777),
    );
    assert_eq!(
        outcome,
        LogicalOutcome::Forwarded(Err(JNWritePipelineError::JStoreFailedAfterNRegistered(
            JGuardError::BackendError
        )))
    );
    assert_eq!(n_backend.state.borrow().pending(), &[777]);
    assert_eq!(n_backend.store_calls.get(), 1);
    assert_eq!(j_backend.store_calls.get(), 1);
}

#[test]
fn execution_order_is_j_then_n_then_downstream_then_n_store_then_j_store() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut j_backend = empty_j_backend();
    j_backend.events = Some(events.clone());
    let mut n_backend = n_backend(NState::new(1));
    n_backend.events = Some(events.clone());
    let (user, exec, secid) = context(SecPermission::Admin);
    let ctx = LogicalIoSecurityContext {
        user: &user,
        exec: &exec,
    };
    let clock = FakeClock {
        current: Ok(1000),
        calls: Cell::new(0),
        events: Some(events.clone()),
    };
    let outcome = LogicalIoBoundary::execute_j_n_secured_write(
        &ctx,
        secid,
        FolderMutationPolicy::Normal,
        &j_policy(),
        &42,
        n_policy(5),
        &42,
        &clock,
        &mut j_backend,
        &mut n_backend,
        b"DATA",
        || Ok(None),
        |payload| {
            assert_eq!(payload, b"DATA");
            events.borrow_mut().push("downstream");
            Ok(777)
        },
    );
    assert_eq!(outcome, LogicalOutcome::Forwarded(Ok(())));
    assert_eq!(
        &*events.borrow(),
        &[
            "j_load",
            "clock",
            "n_load",
            "downstream",
            "n_store",
            "j_store"
        ]
    );
}
