#![cfg(not(target_os = "uefi"))]
extern crate alloc;
#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}
pub mod security {
    pub mod s {
        include!("../src/security/s.rs");
        pub fn authority() -> Authority {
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
use alloc::vec::Vec;
use logical_io::*;
use security::s::{authority, ExecSec, SecId, SecPermission, UserSec};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use storage::{
    folder_policy::FolderMutationPolicy,
    j_guard::{JClock, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState},
    n_j_publication::{
        finalize_auto_commit_reclaim, recover_outstanding_n_j_publications, NJPublicationJournal,
        NJPublicationRecord, NPublicationKind, RetainedOldReclaimer,
    },
    n_mode::NModePolicy,
    n_state::{NCrPolicy, NFactor, NState, NStateBackend, PendingMax},
    verified_candidate::{
        CandidateReclaimer, CandidateRecoveryCatalog, VerifiedCandidate, VerifiedCandidateProducer,
    },
};

type E = Rc<RefCell<Vec<&'static str>>>;
fn context() -> (UserSec, ExecSec, SecId) {
    let a = authority();
    let id = SecId(10);
    let mut u = UserSec::empty();
    let mut e = ExecSec::empty();
    u.mutate(id, SecPermission::ReadWrite, &a).unwrap();
    e.mutate(id, SecPermission::ReadWrite, &a).unwrap();
    (u, e, id)
}
fn policy() -> NCrPolicy {
    NCrPolicy {
        factor: NFactor::N1,
        pending_max: PendingMax::new(5).unwrap(),
    }
}
fn jp() -> JWriteGuardPolicy {
    JWriteGuardPolicy {
        enabled: true,
        guard_window_seconds: 300,
    }
}
struct Clock {
    events: E,
    now: Cell<u64>,
}
impl JClock for Clock {
    fn now_seconds(&self) -> Result<u64, JGuardError> {
        self.events.borrow_mut().push("clock");
        Ok(self.now.get())
    }
}
struct JB {
    state: RefCell<JWriteGuardState>,
    fail: bool,
    stores: Cell<usize>,
    events: E,
}
impl JStateBackend<u64> for JB {
    fn load_state(&self, _: &u64) -> Result<JWriteGuardState, JGuardError> {
        self.events.borrow_mut().push("j_load");
        Ok(*self.state.borrow())
    }
    fn store_state(&mut self, _: &u64, s: JWriteGuardState) -> Result<(), JGuardError> {
        self.events.borrow_mut().push("j_store");
        self.stores.set(self.stores.get() + 1);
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
    fail: bool,
    stores: Cell<usize>,
    events: E,
}
impl NStateBackend<u64, u32> for NB {
    type Error = &'static str;
    fn load_state(&self, _: &u64) -> Result<NState<u32>, Self::Error> {
        self.events.borrow_mut().push("n_load");
        Ok(self.state.borrow().clone())
    }
    fn store_state(&mut self, _: &u64, s: &NState<u32>) -> Result<(), Self::Error> {
        self.events.borrow_mut().push("n_store");
        self.stores.set(self.stores.get() + 1);
        if self.fail {
            return Err("n_store");
        }
        *self.state.borrow_mut() = s.clone();
        Ok(())
    }
}
struct P {
    events: E,
    next_set_id: Cell<u32>,
    next_recovery_id: Cell<u64>,
}
impl VerifiedCandidateProducer<Vec<u8>, u32, u64> for P {
    type Error = &'static str;
    fn prepare_verified_candidate(
        &mut self,
        _: Vec<u8>,
        _: NFactor,
    ) -> Result<VerifiedCandidate<u32, u64>, Self::Error> {
        self.events.borrow_mut().push("producer");
        Ok(VerifiedCandidate::from_verified_parts(
            self.next_set_id.get(),
            self.next_recovery_id.get(),
        ))
    }
}
struct C {
    events: E,
}
impl CandidateRecoveryCatalog<u32, u64> for C {
    type Error = &'static str;
    fn load_outstanding(&self) -> Result<Vec<VerifiedCandidate<u32, u64>>, Self::Error> {
        Ok(Vec::new())
    }
    fn retire(&mut self, _: &u64) -> Result<(), Self::Error> {
        self.events.borrow_mut().push("candidate_retire");
        Ok(())
    }
}
struct R;
impl CandidateReclaimer<u32, u64> for R {
    type Error = &'static str;
    fn reclaim_unreferenced(&mut self, _: &VerifiedCandidate<u32, u64>) -> Result<(), Self::Error> {
        Ok(())
    }
}
struct OldReclaimer {
    calls: Vec<u32>,
    events: E,
}
impl RetainedOldReclaimer<u32> for OldReclaimer {
    type Error = &'static str;
    fn reclaim_retained_old(&mut self, set_id: &u32) -> Result<(), Self::Error> {
        self.calls.push(*set_id);
        self.events.borrow_mut().push("old_reclaim");
        Ok(())
    }
}
struct J {
    records: Vec<NJPublicationRecord<u64, u64, u64, u32>>,
    fail_retire: bool,
    events: E,
}
impl J {
    fn copy(
        r: &NJPublicationRecord<u64, u64, u64, u32>,
    ) -> NJPublicationRecord<u64, u64, u64, u32> {
        let p = match r.publication() {
            NPublicationKind::HumanPending { candidate } => NPublicationKind::HumanPending {
                candidate: *candidate,
            },
            NPublicationKind::AutoCommitted {
                candidate,
                retained_old,
            } => NPublicationKind::AutoCommitted {
                candidate: *candidate,
                retained_old: *retained_old,
            },
        };
        NJPublicationRecord::new_prepared(
            *r.txn_id(),
            *r.n_key(),
            *r.j_key(),
            p,
            r.target_j_stamp(),
        )
    }

    fn auto_record(txn: u64, n_key: u64, j_key: u64) -> NJPublicationRecord<u64, u64, u64, u32> {
        NJPublicationRecord::new_prepared(
            txn,
            n_key,
            j_key,
            NPublicationKind::AutoCommitted {
                candidate: 200,
                retained_old: 100,
            },
            1000,
        )
    }

    fn human_record(txn: u64, n_key: u64, j_key: u64) -> NJPublicationRecord<u64, u64, u64, u32> {
        NJPublicationRecord::new_prepared(
            txn,
            n_key,
            j_key,
            NPublicationKind::HumanPending { candidate: 200 },
            1000,
        )
    }
}
impl NJPublicationJournal<u64, u64, u64, u32> for J {
    type Error = &'static str;
    fn persist_prepared(
        &mut self,
        r: &NJPublicationRecord<u64, u64, u64, u32>,
    ) -> Result<(), Self::Error> {
        self.events.borrow_mut().push("publication_persist");
        self.records.push(Self::copy(r));
        Ok(())
    }
    fn load_outstanding(
        &self,
    ) -> Result<Vec<NJPublicationRecord<u64, u64, u64, u32>>, Self::Error> {
        Ok(self.records.iter().map(Self::copy).collect())
    }
    fn retire(&mut self, t: &u64) -> Result<(), Self::Error> {
        self.events.borrow_mut().push("publication_retire");
        if self.fail_retire {
            Err("retire")
        } else {
            self.records.retain(|r| r.txn_id() != t);
            Ok(())
        }
    }
}

#[test]
fn n09_human_j_failure_is_caught_up_and_retired_by_n08() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: true,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(100)),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: Vec::new(),
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::HumanCr(policy()),
        &2,
        &clock,
        &mut j,
        &mut n,
        1,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        result,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::JStoreFailedAfterNPublished {
                publication_txn_id: 1,
                ..
            }
        ))
    ));
    assert_eq!(journal.records.len(), 1);
    assert_eq!(n.state.borrow().pending(), &[200]);
    assert_eq!(j.state.borrow().last_mutation_stamp, None);
    assert_eq!(j.stores.get(), 1);
    j.fail = false;
    let report = recover_outstanding_n_j_publications(&mut journal, &n, &mut j).unwrap();
    assert_eq!(report.report.j_caught_up, 1);
    assert_eq!(report.report.human_completed, 1);
    assert_eq!(report.report.unpublished_retired, 0);
    assert_eq!(j.state.borrow().last_mutation_stamp, Some(1000));
    assert!(journal.records.is_empty());
}

#[test]
fn n09_human_retire_deferred_is_completed_by_n08() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(100)),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: Vec::new(),
        fail_retire: true,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::HumanCr(policy()),
        &2,
        &clock,
        &mut j,
        &mut n,
        1,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        result,
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::HumanPendingRegistered {
            publication: PublicationIntentStatus::Deferred { txn_id: 1, .. },
            ..
        }))
    ));
    assert_eq!(journal.records.len(), 1);
    assert_eq!(n.state.borrow().pending(), &[200]);
    assert_eq!(j.state.borrow().last_mutation_stamp, Some(1000));
    assert_eq!(j.stores.get(), 1);

    journal.fail_retire = false;
    let report = recover_outstanding_n_j_publications(&mut journal, &n, &mut j).unwrap();
    assert_eq!(report.report.j_already_covered, 1);
    assert_eq!(report.report.j_caught_up, 0);
    assert_eq!(report.report.human_completed, 1);
    assert_eq!(j.stores.get(), 1);
    assert_eq!(j.state.borrow().last_mutation_stamp, Some(1000));
    assert!(journal.records.is_empty());
}

#[test]
fn n09_n_store_failure_is_retired_by_n08_as_unpublished() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(100)),
        fail: true,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: Vec::new(),
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::HumanCr(policy()),
        &2,
        &clock,
        &mut j,
        &mut n,
        1,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        result,
        LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::NStoreFailed {
            error: "n_store",
            ..
        }))
    ));
    assert_eq!(journal.records.len(), 1);
    assert_eq!(*n.state.borrow().committed(), 100);
    assert!(n.state.borrow().pending().is_empty());
    assert_eq!(n.stores.get(), 1);
    assert_eq!(j.state.borrow().last_mutation_stamp, None);
    assert_eq!(j.stores.get(), 0);
    assert_eq!(
        events.borrow().as_slice(),
        &[
            "j_load",
            "clock",
            "n_load",
            "producer",
            "publication_persist",
            "n_store",
            "candidate_retire",
        ]
    );

    let j_stores_before_recovery = j.stores.get();
    let report = recover_outstanding_n_j_publications(&mut journal, &n, &mut j).unwrap();
    assert_eq!(report.report.unpublished_retired, 1);
    assert_eq!(report.report.human_completed, 0);
    assert_eq!(report.report.j_caught_up, 0);
    assert_eq!(report.report.j_already_covered, 0);
    assert_eq!(j.stores.get(), j_stores_before_recovery);
    assert_eq!(*n.state.borrow().committed(), 100);
    assert!(n.state.borrow().pending().is_empty());
    assert_eq!(j.state.borrow().last_mutation_stamp, None);
    assert!(journal.records.is_empty());
}

#[test]
fn n09_auto_j_failure_recovers_exact_reclaim_ticket() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: true,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(100)),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: Vec::new(),
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::AutoCommit(storage::n_auto_commit::NAutoCommitPolicy {
            factor: NFactor::N1,
        }),
        &2,
        &clock,
        &mut j,
        &mut n,
        1,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        result,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::JStoreFailedAfterNPublished {
                publication_txn_id: 1,
                published: PublishedNModeState::AutoCommitted { retained_old: 100 },
                ..
            }
        ))
    ));
    assert_eq!(journal.records.len(), 1);
    match journal.records[0].publication() {
        NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        } => {}
        other => panic!("unexpected publication: {other:?}"),
    }
    assert_eq!(journal.records[0].target_j_stamp(), 1000);
    assert_eq!(*n.state.borrow().committed(), 200);
    assert!(n.state.borrow().pending().is_empty());
    assert_eq!(j.state.borrow().last_mutation_stamp, None);
    assert_eq!(j.stores.get(), 1);

    j.fail = false;
    let batch = recover_outstanding_n_j_publications(&mut journal, &n, &mut j).unwrap();
    assert_eq!(batch.report.unpublished_retired, 0);
    assert_eq!(batch.report.human_completed, 0);
    assert_eq!(batch.report.j_caught_up, 1);
    assert_eq!(batch.report.j_already_covered, 0);
    assert_eq!(j.state.borrow().last_mutation_stamp, Some(1000));
    assert_eq!(batch.auto_reclaim_tickets.len(), 1);
    assert_eq!(batch.auto_reclaim_tickets[0].txn_id(), &1);
    assert_eq!(batch.auto_reclaim_tickets[0].retained_old(), &100);
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(journal.records.len(), 1);
}

#[test]
fn n09_auto_success_ticket_finalizes_same_journal_intent() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(100)),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: Vec::new(),
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut candidate_reclaimer = R;
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::AutoCommit(storage::n_auto_commit::NAutoCommitPolicy {
            factor: NFactor::N1,
        }),
        &2,
        &clock,
        &mut j,
        &mut n,
        1,
        &mut journal,
        &mut p,
        &mut c,
        &mut candidate_reclaimer,
        b"x",
        || Ok(None),
    );
    let ticket = match result {
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::AutoCommitted {
            reclaim,
            recovery: RecoveryMarkerStatus::Retired,
        })) => reclaim,
        other => panic!("unexpected write result: {other:?}"),
    };
    assert_eq!(ticket.txn_id(), &1);
    assert_eq!(ticket.retained_old(), &100);
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(j.state.borrow().last_mutation_stamp, Some(1000));
    assert_eq!(journal.records.len(), 1);
    assert_eq!(
        events.borrow().as_slice(),
        &[
            "j_load",
            "clock",
            "n_load",
            "producer",
            "publication_persist",
            "n_store",
            "j_store",
            "candidate_retire"
        ]
    );

    events.borrow_mut().clear();
    let mut old_reclaimer = OldReclaimer {
        calls: Vec::new(),
        events: events.clone(),
    };
    finalize_auto_commit_reclaim(&mut journal, &mut old_reclaimer, ticket).unwrap();
    assert_eq!(old_reclaimer.calls, vec![100]);
    assert_eq!(
        events.borrow().as_slice(),
        &["old_reclaim", "publication_retire"]
    );
    assert!(journal.records.is_empty());
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(j.state.borrow().last_mutation_stamp, Some(1000));
}

#[test]
fn n10_auto_outstanding_publication_blocks_superseding_write() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(200)),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: vec![J::auto_record(1, 2, 1)],
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;
    let reads = Cell::new(0);
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::AutoCommit(storage::n_auto_commit::NAutoCommitPolicy {
            factor: NFactor::N1,
        }),
        &2,
        &clock,
        &mut j,
        &mut n,
        2,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || {
            reads.set(reads.get() + 1);
            Ok(None)
        },
    );
    assert!(matches!(
        result,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::PublicationRecoveryRequired
        ))
    ));
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(n.stores.get(), 0);
    assert_eq!(j.stores.get(), 0);
    assert!(events.borrow().is_empty());
    assert_eq!(reads.get(), 0);
    assert_eq!(p.events.borrow().len(), 0);
    assert_eq!(journal.records.len(), 1);
    assert_eq!(journal.records[0].txn_id(), &1);
    assert_eq!(
        journal.records[0].publication(),
        &NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100
        }
    );
}

#[test]
fn n10_human_outstanding_publication_blocks_next_write_before_j_guard() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut state = NState::new(100);
    assert_eq!(
        state.append_verified_pending(200, policy()).unwrap(),
        storage::n_state::NAppendOutcome::Appended
    );
    let mut n = NB {
        state: RefCell::new(state),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: vec![J::human_record(1, 2, 1)],
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::HumanCr(policy()),
        &2,
        &clock,
        &mut j,
        &mut n,
        2,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        result,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::PublicationRecoveryRequired
        ))
    ));
    assert_eq!(n.state.borrow().pending(), &[200]);
    assert_eq!(n.stores.get(), 0);
    assert!(events.borrow().is_empty());
    assert_eq!(journal.records.len(), 1);
}

#[test]
fn n10_unrelated_outstanding_publication_does_not_block_write() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(100)),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: vec![J::auto_record(9, 20, 10)],
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;
    let result = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::HumanCr(policy()),
        &2,
        &clock,
        &mut j,
        &mut n,
        2,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        result,
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::HumanPendingRegistered { .. }))
    ));
    assert_eq!(journal.records.len(), 1);
    assert_eq!(journal.records[0].txn_id(), &9);
    assert!(events.borrow().contains(&"producer"));
    assert!(!matches!(
        result,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::PublicationRecoveryRequired
        ))
    ));
}

#[test]
fn n10_auto_recovery_barrier_releases_only_after_reclaim_finalize() {
    let events = Rc::new(RefCell::new(Vec::new()));
    let (u, e, id) = context();
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let mut j = JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: None,
        }),
        fail: true,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let mut n = NB {
        state: RefCell::new(NState::new(100)),
        fail: false,
        stores: Cell::new(0),
        events: events.clone(),
    };
    let clock = Clock {
        events: events.clone(),
        now: Cell::new(1000),
    };
    let mut journal = J {
        records: Vec::new(),
        fail_retire: false,
        events: events.clone(),
    };
    let mut p = P {
        events: events.clone(),
        next_set_id: Cell::new(200),
        next_recovery_id: Cell::new(900),
    };
    let mut c = C {
        events: events.clone(),
    };
    let mut r = R;

    let first = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::AutoCommit(storage::n_auto_commit::NAutoCommitPolicy {
            factor: NFactor::N1,
        }),
        &2,
        &clock,
        &mut j,
        &mut n,
        1,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        first,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::JStoreFailedAfterNPublished {
                publication_txn_id: 1,
                ..
            }
        ))
    ));
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(journal.records.len(), 1);

    j.fail = false;
    let batch = recover_outstanding_n_j_publications(&mut journal, &n, &mut j).unwrap();
    assert_eq!(batch.report.j_caught_up, 1);
    assert_eq!(batch.auto_reclaim_tickets.len(), 1);
    let ticket = batch.auto_reclaim_tickets.into_iter().next().unwrap();
    assert_eq!(ticket.txn_id(), &1);
    assert_eq!(ticket.retained_old(), &100);
    assert_eq!(journal.records.len(), 1);

    p.next_set_id.set(300);
    p.next_recovery_id.set(901);
    let reads = Cell::new(0);
    let n_stores_before = n.stores.get();
    let j_stores_before = j.stores.get();
    events.borrow_mut().clear();
    let blocked = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::AutoCommit(storage::n_auto_commit::NAutoCommitPolicy {
            factor: NFactor::N1,
        }),
        &2,
        &clock,
        &mut j,
        &mut n,
        2,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || {
            reads.set(reads.get() + 1);
            Ok(None)
        },
    );
    assert!(matches!(
        blocked,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::PublicationRecoveryRequired
        ))
    ));
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(n.stores.get(), n_stores_before);
    assert_eq!(j.stores.get(), j_stores_before);
    assert!(events.borrow().is_empty());
    assert_eq!(reads.get(), 0);
    assert_eq!(journal.records.len(), 1);

    let mut old = OldReclaimer {
        calls: Vec::new(),
        events: events.clone(),
    };
    events.borrow_mut().clear();
    finalize_auto_commit_reclaim(&mut journal, &mut old, ticket).unwrap();
    assert_eq!(old.calls, vec![100]);
    assert_eq!(
        events.borrow().as_slice(),
        &["old_reclaim", "publication_retire"]
    );
    assert!(journal.records.is_empty());

    clock.now.set(1400);
    events.borrow_mut().clear();
    let second = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        NModePolicy::AutoCommit(storage::n_auto_commit::NAutoCommitPolicy {
            factor: NFactor::N1,
        }),
        &2,
        &clock,
        &mut j,
        &mut n,
        2,
        &mut journal,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    match second {
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::AutoCommitted {
            reclaim, ..
        })) => {
            assert_eq!(reclaim.txn_id(), &2);
            assert_eq!(reclaim.retained_old(), &200);
        }
        other => panic!("unexpected second write result: {other:?}"),
    }
    assert_eq!(*n.state.borrow().committed(), 300);
    assert_eq!(journal.records.len(), 1);
    assert_eq!(journal.records[0].txn_id(), &2);
}
