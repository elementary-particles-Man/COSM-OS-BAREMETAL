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
use logical_io::*;
use security::s::{create_test_authority, ExecSec, SecId, SecPermission, UserSec};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use storage::{
    folder_policy::FolderMutationPolicy,
    j_guard::{JClock, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState},
    n_auto_commit::NAutoCommitPolicy,
    n_mode::NModePolicy,
    n_state::{NCrPolicy, NFactor, NState, NStateBackend, PendingMax},
};

fn ctx(p: SecPermission) -> (UserSec, ExecSec, SecId) {
    let a = create_test_authority();
    let id = SecId(10);
    let mut u = UserSec::empty();
    let mut e = ExecSec::empty();
    u.mutate(id, p, &a).unwrap();
    e.mutate(id, p, &a).unwrap();
    (u, e, id)
}
fn jp() -> JWriteGuardPolicy {
    JWriteGuardPolicy {
        enabled: true,
        guard_window_seconds: 300,
    }
}
fn hp() -> NCrPolicy {
    NCrPolicy {
        factor: NFactor::N1,
        pending_max: PendingMax::new(5).unwrap(),
    }
}
fn ap() -> NAutoCommitPolicy {
    NAutoCommitPolicy {
        factor: NFactor::N1,
    }
}

struct Clock {
    now: u64,
    calls: Cell<usize>,
    events: Option<Rc<RefCell<Vec<&'static str>>>>,
}
impl JClock for Clock {
    fn now_seconds(&self) -> Result<u64, JGuardError> {
        self.calls.set(self.calls.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("clock");
        }
        Ok(self.now)
    }
}
struct JB {
    state: RefCell<JWriteGuardState>,
    loads: Cell<usize>,
    stores: Cell<usize>,
    fail: bool,
    events: Option<Rc<RefCell<Vec<&'static str>>>>,
}
impl JStateBackend<u64> for JB {
    fn load_state(&self, _: &u64) -> Result<JWriteGuardState, JGuardError> {
        self.loads.set(self.loads.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("j_load");
        }
        Ok(*self.state.borrow())
    }
    fn store_state(&mut self, _: &u64, s: JWriteGuardState) -> Result<(), JGuardError> {
        self.stores.set(self.stores.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("j_store");
        }
        if self.fail {
            Err(JGuardError::BackendError)
        } else {
            *self.state.borrow_mut() = s;
            Ok(())
        }
    }
}
struct NB {
    state: RefCell<NState<u32>>,
    loads: Cell<usize>,
    stores: Cell<usize>,
    fail: bool,
    events: Option<Rc<RefCell<Vec<&'static str>>>>,
}
impl NStateBackend<u64, u32> for NB {
    type Error = &'static str;
    fn load_state(&self, _: &u64) -> Result<NState<u32>, Self::Error> {
        self.loads.set(self.loads.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("n_load");
        }
        Ok(self.state.borrow().clone())
    }
    fn store_state(&mut self, _: &u64, s: &NState<u32>) -> Result<(), Self::Error> {
        self.stores.set(self.stores.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("n_store");
        }
        if self.fail {
            Err("store")
        } else {
            *self.state.borrow_mut() = s.clone();
            Ok(())
        }
    }
}
fn jb(fail: bool) -> JB {
    JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        loads: Cell::new(0),
        stores: Cell::new(0),
        fail,
        events: None,
    }
}
fn nb(s: NState<u32>, fail: bool) -> NB {
    NB {
        state: RefCell::new(s),
        loads: Cell::new(0),
        stores: Cell::new(0),
        fail,
        events: None,
    }
}
fn run(
    mode: NModePolicy,
    perm: SecPermission,
    j: &mut JB,
    n: &mut NB,
    read: impl FnOnce() -> Result<Option<Vec<u8>>, ()>,
    write: impl FnOnce(Vec<u8>) -> Result<u32, ()>,
) -> LogicalOutcome<Result<NModeWriteSuccess<u32>, NModeWritePipelineError<u32, &'static str>>> {
    let (u, e, id) = ctx(perm);
    let c = Clock {
        now: 1000,
        calls: Cell::new(0),
        events: None,
    };
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    LogicalIoBoundary::execute_j_n_mode_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        mode,
        &2,
        &c,
        j,
        n,
        b"x",
        read,
        write,
    )
}

#[test]
fn human_mode_registers_pending_without_auto_commit() {
    let mut j = jb(false);
    let mut n = nb(NState::new(100), false);
    let r = run(
        NModePolicy::HumanCr(hp()),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        || Ok(None),
        |_| Ok(200),
    );
    assert_eq!(
        r,
        LogicalOutcome::Forwarded(Ok(NModeWriteSuccess::HumanPendingRegistered))
    );
    assert_eq!(*n.state.borrow().committed(), 100);
    assert_eq!(n.state.borrow().pending(), &[200]);
}
#[test]
fn human_mode_cr_required_stops_before_downstream() {
    let mut s = NState::new(100);
    for i in 0..5 {
        s.append_verified_pending(i, hp()).unwrap();
    }
    let mut j = jb(false);
    let mut n = nb(s, false);
    let calls = Cell::new(0);
    let r = run(
        NModePolicy::HumanCr(hp()),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        || Ok(None),
        |_| {
            calls.set(1);
            Ok(200)
        },
    );
    assert!(matches!(
        r,
        LogicalOutcome::Forwarded(Err(NModeWritePipelineError::HumanCr(
            JNWritePipelineError::NCrRequired
        )))
    ));
    assert_eq!(calls.get(), 0);
    assert_eq!(n.stores.get(), 0);
}
#[test]
fn auto_mode_commits_new_without_pending() {
    let mut j = jb(false);
    let mut n = nb(NState::new(100), false);
    let r = run(
        NModePolicy::AutoCommit(ap()),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        || Ok(None),
        |_| Ok(200),
    );
    assert_eq!(
        r,
        LogicalOutcome::Forwarded(Ok(NModeWriteSuccess::AutoCommitted { reclaim_old: 100 }))
    );
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(n.state.borrow().pending_count(), 0);
}
#[test]
fn successive_auto_mode_writes_never_require_cr() {
    let mut j = jb(false);
    let mut n = nb(NState::new(100), false);
    assert!(matches!(
        run(
            NModePolicy::AutoCommit(ap()),
            SecPermission::ReadWrite,
            &mut j,
            &mut n,
            || Ok(None),
            |_| Ok(200)
        ),
        LogicalOutcome::Forwarded(Ok(_))
    ));
    j.state = RefCell::new(JWriteGuardState {
        last_mutation_stamp: None,
    });
    assert!(matches!(
        run(
            NModePolicy::AutoCommit(ap()),
            SecPermission::ReadWrite,
            &mut j,
            &mut n,
            || Ok(None),
            |_| Ok(300)
        ),
        LogicalOutcome::Forwarded(Ok(NModeWriteSuccess::AutoCommitted { reclaim_old: 200 }))
    ));
    assert_eq!(n.state.borrow().pending_count(), 0);
}
#[test]
fn auto_mode_rejects_existing_pending_before_downstream() {
    let mut s = NState::new(100);
    s.append_verified_pending(150, hp()).unwrap();
    let mut j = jb(false);
    let mut n = nb(s, false);
    let c = Cell::new(0);
    let r = run(
        NModePolicy::AutoCommit(ap()),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        || Ok(None),
        |_| {
            c.set(1);
            Ok(2)
        },
    );
    assert!(matches!(
        r,
        LogicalOutcome::Forwarded(Err(NModeWritePipelineError::AutoCommit(
            JNAutoCommitPipelineError::NStateError(_)
        )))
    ));
    assert_eq!(c.get(), 0);
}
#[test]
fn s_denial_stops_both_modes_before_all_side_effects() {
    for p in [SecPermission::Deny, SecPermission::ReadOnly] {
        for m in [NModePolicy::HumanCr(hp()), NModePolicy::AutoCommit(ap())] {
            let mut j = jb(false);
            let mut n = nb(NState::new(1), false);
            let c = Cell::new(0);
            let r = run(
                m,
                p,
                &mut j,
                &mut n,
                || {
                    c.set(1);
                    Ok(None)
                },
                |_| {
                    c.set(2);
                    Ok(2)
                },
            );
            assert_eq!(r, LogicalOutcome::SuppressedNoMutation);
            assert_eq!(c.get(), 0);
            assert_eq!(j.loads.get(), 0);
            assert_eq!(n.loads.get(), 0);
        }
    }
}
#[test]
fn j_guarded_stops_both_modes_before_n() {
    for m in [NModePolicy::HumanCr(hp()), NModePolicy::AutoCommit(ap())] {
        let mut j = jb(false);
        j.state = RefCell::new(JWriteGuardState {
            last_mutation_stamp: Some(999),
        });
        let mut n = nb(NState::new(1), false);
        let r = run(
            m,
            SecPermission::ReadWrite,
            &mut j,
            &mut n,
            || Ok(None),
            |_| Ok(2),
        );
        assert!(matches!(r, LogicalOutcome::Forwarded(Err(_))));
        assert_eq!(n.loads.get(), 0);
    }
}
#[test]
fn auto_n_store_failure_stops_before_j_and_keeps_candidate() {
    let mut j = jb(false);
    let mut n = nb(NState::new(100), true);
    let r = run(
        NModePolicy::AutoCommit(ap()),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        || Ok(None),
        |_| Ok(200),
    );
    assert!(matches!(
        r,
        LogicalOutcome::Forwarded(Err(NModeWritePipelineError::AutoCommit(
            JNAutoCommitPipelineError::NStoreFailed { candidate: 200, .. }
        )))
    ));
    assert_eq!(j.stores.get(), 0);
    assert_eq!(*n.state.borrow().committed(), 100);
}
#[test]
fn auto_j_store_failure_reports_retained_old_after_n_commit() {
    let mut j = jb(true);
    let mut n = nb(NState::new(100), false);
    let r = run(
        NModePolicy::AutoCommit(ap()),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        || Ok(None),
        |_| Ok(200),
    );
    assert!(matches!(
        r,
        LogicalOutcome::Forwarded(Err(NModeWritePipelineError::AutoCommit(
            JNAutoCommitPipelineError::JStoreFailedAfterNAutoCommit {
                retained_old: 100,
                ..
            }
        )))
    ));
    assert_eq!(*n.state.borrow().committed(), 200);
}
#[test]
fn append_only_respects_mode_semantics() {
    for m in [NModePolicy::HumanCr(hp()), NModePolicy::AutoCommit(ap())] {
        let mut j = jb(false);
        let mut n = nb(NState::new(1), false);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let x = seen.clone();
        let (u, e, id) = ctx(SecPermission::ReadWrite);
        let sc = LogicalIoSecurityContext { user: &u, exec: &e };
        let r = LogicalIoBoundary::execute_j_n_mode_secured_write(
            &sc,
            id,
            FolderMutationPolicy::AppendOnly,
            &jp(),
            &1,
            m,
            &2,
            &Clock {
                now: 1000,
                calls: Cell::new(0),
                events: None,
            },
            &mut j,
            &mut n,
            b"DEF",
            || Ok(Some(b"ABC".to_vec())),
            move |v| {
                *x.borrow_mut() = v;
                Ok(2)
            },
        );
        assert!(matches!(r, LogicalOutcome::Forwarded(Ok(_))));
        assert_eq!(&*seen.borrow(), b"ABCDEF");
    }
}
fn ordered(mode: NModePolicy) -> Vec<&'static str> {
    let e = Rc::new(RefCell::new(Vec::new()));
    let mut j = jb(false);
    j.events = Some(e.clone());
    let mut n = nb(NState::new(1), false);
    n.events = Some(e.clone());
    let c = Clock {
        now: 1000,
        calls: Cell::new(0),
        events: Some(e.clone()),
    };
    let (u, x, id) = ctx(SecPermission::ReadWrite);
    let sc = LogicalIoSecurityContext { user: &u, exec: &x };
    let _ = LogicalIoBoundary::execute_j_n_mode_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        mode,
        &2,
        &c,
        &mut j,
        &mut n,
        b"x",
        || Ok(None),
        |_| {
            e.borrow_mut().push("downstream");
            Ok(2)
        },
    );
    let result = e.borrow().clone();
    result
}
#[test]
fn auto_success_execution_order_is_j_then_n_then_downstream_then_n_store_then_j_store() {
    assert_eq!(
        ordered(NModePolicy::AutoCommit(ap())),
        vec![
            "j_load",
            "clock",
            "n_load",
            "downstream",
            "n_store",
            "j_store"
        ]
    );
}
#[test]
fn human_success_execution_order_remains_j_then_n_then_downstream_then_n_store_then_j_store() {
    assert_eq!(
        ordered(NModePolicy::HumanCr(hp())),
        vec![
            "j_load",
            "clock",
            "n_load",
            "downstream",
            "n_store",
            "j_store"
        ]
    );
}
