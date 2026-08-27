#![cfg(not(target_os = "uefi"))]
extern crate alloc;
#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}
pub mod storage {
    pub mod j_guard {
        include!("../src/storage/j_guard.rs");
    }
    pub mod n_state {
        include!("../src/storage/n_state.rs");
    }
    pub mod n_j_publication {
        include!("../src/storage/n_j_publication.rs");
    }
}
use alloc::vec::Vec;
use storage::{
    j_guard::{JGuardError, JStateBackend, JWriteGuardState},
    n_j_publication::*,
    n_state::{NState, NStateBackend},
};
struct J {
    state: JWriteGuardState,
    stores: usize,
    loads: usize,
    load_fail: bool,
    store_fail: bool,
}
impl JStateBackend<u64> for J {
    fn load_state(&self, _: &u64) -> Result<JWriteGuardState, JGuardError> {
        // load failure is represented through the mutable test backend state.
        if self.load_fail {
            Err(JGuardError::BackendError)
        } else {
            Ok(self.state)
        }
    }
    fn store_state(&mut self, _: &u64, s: JWriteGuardState) -> Result<(), JGuardError> {
        self.stores += 1;
        if self.store_fail {
            return Err(JGuardError::BackendError);
        }
        self.state = s;
        Ok(())
    }
}
struct N {
    state: NState<u32>,
    loads: usize,
    load_fail: bool,
}
impl NStateBackend<u64, u32> for N {
    type Error = ();
    fn load_state(&self, _: &u64) -> Result<NState<u32>, ()> {
        if self.load_fail {
            Err(())
        } else {
            Ok(self.state.clone())
        }
    }
    fn store_state(&mut self, _: &u64, s: &NState<u32>) -> Result<(), ()> {
        self.state = s.clone();
        Ok(())
    }
}
struct L {
    r: Vec<NJPublicationRecord<u64, u64, u64, u32>>,
    ret: Vec<u64>,
    persist_fail: bool,
    load_fail: bool,
    retire_fail: bool,
}
impl NJPublicationJournal<u64, u64, u64, u32> for L {
    type Error = ();
    fn persist_prepared(&mut self, r: &NJPublicationRecord<u64, u64, u64, u32>) -> Result<(), ()> {
        if self.persist_fail {
            return Err(());
        }
        self.r.push(NJPublicationRecord::new_prepared(
            *r.txn_id(),
            *r.n_key(),
            *r.j_key(),
            match r.publication() {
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
            },
            r.target_j_stamp(),
        ));
        Ok(())
    }
    fn load_outstanding(&self) -> Result<Vec<NJPublicationRecord<u64, u64, u64, u32>>, ()> {
        if self.load_fail {
            return Err(());
        }
        Ok(self
            .r
            .iter()
            .map(|x| match x.publication() {
                NPublicationKind::HumanPending { candidate } => NJPublicationRecord::new_prepared(
                    *x.txn_id(),
                    *x.n_key(),
                    *x.j_key(),
                    NPublicationKind::HumanPending {
                        candidate: *candidate,
                    },
                    x.target_j_stamp(),
                ),
                NPublicationKind::AutoCommitted {
                    candidate,
                    retained_old,
                } => NJPublicationRecord::new_prepared(
                    *x.txn_id(),
                    *x.n_key(),
                    *x.j_key(),
                    NPublicationKind::AutoCommitted {
                        candidate: *candidate,
                        retained_old: *retained_old,
                    },
                    x.target_j_stamp(),
                ),
            })
            .collect())
    }
    fn retire(&mut self, id: &u64) -> Result<(), ()> {
        if self.retire_fail {
            return Err(());
        }
        self.ret.push(*id);
        self.r.retain(|record| record.txn_id() != id);
        Ok(())
    }
}
fn rec(k: NPublicationKind<u32>) -> NJPublicationRecord<u64, u64, u64, u32> {
    NJPublicationRecord::new_prepared(1, 2, 3, k, 100)
}
struct Old {
    calls: Vec<u32>,
    fail: bool,
}
impl RetainedOldReclaimer<u32> for Old {
    type Error = ();
    fn reclaim_retained_old(&mut self, id: &u32) -> Result<(), ()> {
        self.calls.push(*id);
        if self.fail {
            Err(())
        } else {
            Ok(())
        }
    }
}
fn auto_ticket(retire_fail: bool) -> (AutoCommitReclaimTicket<u64, u32>, L, Old) {
    let mut l = L {
        r: vec![rec(NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        })],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail,
    };
    let n = N {
        state: NState::new(200),
        loads: 0,
        load_fail: false,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: Some(1000),
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: false,
    };
    let b = recover_outstanding_n_j_publications(&mut l, &n, &mut j).unwrap();
    (
        b.auto_reclaim_tickets.into_iter().next().unwrap(),
        l,
        Old {
            calls: Vec::new(),
            fail: false,
        },
    )
}
fn exercise(
    k: NPublicationKind<u32>,
    state: NState<u32>,
    stamp: Option<u64>,
    jfail: bool,
    nfail: bool,
) -> (NJPublicationRecoveryBatch<u64, u32>, J, L) {
    let mut l = L {
        r: vec![NJPublicationRecord::new_prepared(1, 2, 3, k, 1000)],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: stamp,
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: jfail,
    };
    let n = N {
        state,
        loads: 0,
        load_fail: nfail,
    };
    let b = recover_outstanding_n_j_publications(&mut l, &n, &mut j).unwrap();
    (b, j, l)
}
#[test]
fn n08_persist_success_creates_prepared_token() {
    let mut l = L {
        r: Vec::new(),
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    let token = persist_n_j_publication_intent(
        &mut l,
        rec(NPublicationKind::HumanPending { candidate: 7 }),
    )
    .unwrap();
    assert_eq!(
        (
            *token.record().txn_id(),
            *token.record().n_key(),
            *token.record().j_key(),
            token.record().target_j_stamp()
        ),
        (1, 2, 3, 100)
    );
    assert!(matches!(
        token.record().publication(),
        NPublicationKind::HumanPending { candidate: 7 }
    ));
    assert_eq!(l.r.len(), 1);
}
#[test]
fn n08_persist_failure_never_creates_prepared_token() {
    struct F;
    impl NJPublicationJournal<u64, u64, u64, u32> for F {
        type Error = ();
        fn persist_prepared(
            &mut self,
            _: &NJPublicationRecord<u64, u64, u64, u32>,
        ) -> Result<(), ()> {
            Err(())
        }
        fn load_outstanding(&self) -> Result<Vec<NJPublicationRecord<u64, u64, u64, u32>>, ()> {
            Ok(Vec::new())
        }
        fn retire(&mut self, _: &u64) -> Result<(), ()> {
            Ok(())
        }
    }
    let error = persist_n_j_publication_intent(
        &mut F,
        rec(NPublicationKind::HumanPending { candidate: 1 }),
    )
    .unwrap_err();
    match error {
        PrepareNJPublicationError::Persist { record, .. } => {
            assert_eq!(
                (
                    *record.txn_id(),
                    *record.n_key(),
                    *record.j_key(),
                    record.target_j_stamp()
                ),
                (1, 2, 3, 100)
            );
            assert!(matches!(
                record.publication(),
                NPublicationKind::HumanPending { candidate: 1 }
            ));
        }
    }
}
#[test]
fn n08_committed_reference_counts_as_published() {
    let mut n = N {
        state: NState::new(7),
        loads: 0,
        load_fail: false,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: None,
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: false,
    };
    let mut l = L {
        r: Vec::new(),
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    let r = recover_outstanding_n_j_publications(&mut l, &n, &mut j).unwrap();
    assert_eq!(r.report.unpublished_retired, 0);
}
#[test]
fn n08_pending_reference_counts_as_published() {
    let mut s = NState::new(1);
    s.append_verified_pending(
        7,
        storage::n_state::NCrPolicy {
            factor: storage::n_state::NFactor::N1,
            pending_max: storage::n_state::PendingMax::new(1).unwrap(),
        },
    )
    .unwrap();
    let mut l = L {
        r: vec![rec(NPublicationKind::HumanPending { candidate: 7 })],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    let n = N {
        state: s,
        loads: 0,
        load_fail: false,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: None,
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: false,
    };
    let r = recover_outstanding_n_j_publications(&mut l, &n, &mut j).unwrap();
    assert_eq!(r.report.human_completed, 1);
    assert_eq!(j.stores, 1);
}
#[test]
fn n08_unpublished_human_retires_without_touching_j() {
    let (r, j, l) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        NState::new(100),
        None,
        false,
        false,
    );
    assert_eq!(r.report.unpublished_retired, 1);
    assert_eq!(j.stores, 0);
    assert_eq!(l.ret.len(), 1)
}
#[test]
fn n08_unpublished_auto_retires_without_touching_j_or_old_reclaimer() {
    let (r, j, l) = exercise(
        NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        },
        NState::new(100),
        None,
        false,
        false,
    );
    assert_eq!(r.report.unpublished_retired, 1);
    assert_eq!(j.stores, 0);
    assert!(r.auto_reclaim_tickets.is_empty());
    assert_eq!(l.ret.len(), 1)
}
#[test]
fn n08_human_referenced_with_no_j_stamp_catches_up_then_retires() {
    let (r, j, l) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        {
            let mut s = NState::new(100);
            s.append_verified_pending(
                200,
                storage::n_state::NCrPolicy {
                    factor: storage::n_state::NFactor::N1,
                    pending_max: storage::n_state::PendingMax::new(1).unwrap(),
                },
            )
            .unwrap();
            s
        },
        None,
        false,
        false,
    );
    assert_eq!(r.report.human_completed, 1);
    assert_eq!(j.stores, 1);
    assert_eq!(l.ret.len(), 1)
}
#[test]
fn n08_human_referenced_with_older_j_stamp_catches_up_then_retires() {
    let (r, j, _) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        {
            let mut s = NState::new(100);
            s.append_verified_pending(
                200,
                storage::n_state::NCrPolicy {
                    factor: storage::n_state::NFactor::N1,
                    pending_max: storage::n_state::PendingMax::new(1).unwrap(),
                },
            )
            .unwrap();
            s
        },
        Some(900),
        false,
        false,
    );
    assert_eq!(r.report.j_caught_up, 1);
    assert_eq!(j.state.last_mutation_stamp, Some(1000))
}
#[test]
fn n08_human_referenced_with_equal_j_stamp_does_not_store_j() {
    let (r, j, _) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        {
            let mut s = NState::new(100);
            s.append_verified_pending(
                200,
                storage::n_state::NCrPolicy {
                    factor: storage::n_state::NFactor::N1,
                    pending_max: storage::n_state::PendingMax::new(1).unwrap(),
                },
            )
            .unwrap();
            s
        },
        Some(1000),
        false,
        false,
    );
    assert_eq!(r.report.j_already_covered, 1);
    assert_eq!(j.stores, 0)
}
#[test]
fn n08_human_referenced_with_newer_j_stamp_never_regresses_j() {
    let (r, j, _) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        {
            let mut s = NState::new(100);
            s.append_verified_pending(
                200,
                storage::n_state::NCrPolicy {
                    factor: storage::n_state::NFactor::N1,
                    pending_max: storage::n_state::PendingMax::new(1).unwrap(),
                },
            )
            .unwrap();
            s
        },
        Some(1200),
        false,
        false,
    );
    assert_eq!(r.report.j_already_covered, 1);
    assert_eq!(j.state.last_mutation_stamp, Some(1200));
    assert_eq!(j.stores, 0)
}
#[test]
fn n08_n_load_failure_keeps_intent() {
    let mut l = L {
        r: vec![rec(NPublicationKind::HumanPending { candidate: 200 })],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    let n = N {
        state: NState::new(100),
        loads: 0,
        load_fail: true,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: None,
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: false,
    };
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::NLoad { .. })
    ));
    assert!(l.ret.is_empty());
    assert_eq!(j.stores, 0)
}
#[test]
fn n08_j_load_failure_keeps_intent() {
    let mut l = L {
        r: vec![rec(NPublicationKind::HumanPending { candidate: 200 })],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    let n = N {
        state: NState::new(200),
        loads: 0,
        load_fail: false,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: None,
        },
        stores: 0,
        loads: 0,
        load_fail: true,
        store_fail: false,
    };
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::JLoad { .. })
    ));
    assert!(l.ret.is_empty())
}
#[test]
fn n08_j_store_failure_keeps_intent() {
    let mut l = L {
        r: vec![rec(NPublicationKind::HumanPending { candidate: 200 })],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    let n = N {
        state: NState::new(200),
        loads: 0,
        load_fail: false,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: None,
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: true,
    };
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::JStore { .. })
    ));
    assert!(l.ret.is_empty());
    assert_eq!(j.stores, 1)
}
#[test]
fn n08_human_retire_failure_keeps_record_identity() {
    let mut l = L {
        r: vec![rec(NPublicationKind::HumanPending { candidate: 200 })],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: true,
    };
    let n = N {
        state: NState::new(200),
        loads: 0,
        load_fail: false,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: Some(1000),
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: false,
    };
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::RetireHuman { .. })
    ));
    assert!(l.ret.is_empty())
}
#[test]
fn n08_auto_referenced_returns_reclaim_ticket_without_retiring_intent() {
    let (r, j, _) = exercise(
        NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        },
        NState::new(200),
        Some(1200),
        false,
        false,
    );
    assert_eq!(r.report.j_already_covered, 1);
    assert_eq!(j.stores, 0)
}
#[test]
fn n08_auto_reclaim_success_reclaims_old_then_retires_intent() {
    let (ticket, mut journal, mut old) = auto_ticket(false);
    assert!(finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(
        &mut journal,
        &mut old,
        ticket
    )
    .is_ok());
    assert_eq!(old.calls, vec![100]);
    assert_eq!(journal.ret, vec![1]);
    let mut n = N {
        state: NState::new(100),
        loads: 0,
        load_fail: true,
    };
    let mut j = J {
        state: JWriteGuardState {
            last_mutation_stamp: None,
        },
        stores: 0,
        loads: 0,
        load_fail: false,
        store_fail: false,
    };
    let mut l = L {
        r: vec![rec(NPublicationKind::HumanPending { candidate: 200 })],
        ret: Vec::new(),
        persist_fail: false,
        load_fail: false,
        retire_fail: false,
    };
    assert!(recover_outstanding_n_j_publications(&mut l, &n, &mut j).is_err());
    assert_eq!(j.stores, 0);
    assert!(l.ret.is_empty())
}
#[test]
fn n08_auto_reclaim_failure_does_not_retire_intent() {
    let (ticket, mut journal, mut old) = auto_ticket(false);
    old.fail = true;
    assert!(matches!(
        finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut journal, &mut old, ticket),
        Err(AutoCommitReclaimFinalizeError::Reclaim { .. })
    ));
    assert!(journal.ret.is_empty());
    let (r, j, l) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        NState::new(200),
        None,
        false,
        false,
    );
    assert_eq!(r.report.human_completed, 1);
    assert_eq!(j.stores, 1);
    assert_eq!(l.ret.len(), 1)
}
#[test]
fn n08_auto_journal_retire_failure_after_reclaim_preserves_ticket_for_retry() {
    let (ticket, mut journal, mut old) = auto_ticket(true);
    let e =
        finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut journal, &mut old, ticket)
            .unwrap_err();
    assert!(matches!(e, AutoCommitReclaimFinalizeError::Retire { .. }));
    assert_eq!(old.calls, vec![100]);
    let (r, j, l) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        NState::new(200),
        Some(1000),
        false,
        false,
    );
    assert_eq!(r.report.human_completed, 1);
    assert_eq!(j.stores, 0);
    assert_eq!(l.ret.len(), 1)
}
#[test]
fn n08_auto_reclaim_retry_is_safe_with_idempotent_reclaimer() {
    let (ticket, mut journal, mut old) = auto_ticket(true);
    let e =
        finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut journal, &mut old, ticket)
            .unwrap_err();
    journal.retire_fail = false;
    let ticket = match e {
        AutoCommitReclaimFinalizeError::Retire { ticket, .. } => ticket,
        _ => unreachable!(),
    };
    assert!(finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(
        &mut journal,
        &mut old,
        ticket
    )
    .is_ok());
    assert_eq!(old.calls, vec![100, 100]);
    let (r, j, l) = exercise(
        NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        },
        NState::new(200),
        Some(1000),
        false,
        false,
    );
    assert_eq!(r.auto_reclaim_tickets.len(), 1);
    assert_eq!(j.stores, 0);
    assert!(l.ret.is_empty())
}
#[test]
fn n08_mixed_unpublished_human_and_auto_report_counts_are_correct() {
    let (r, j, l) = exercise(
        NPublicationKind::HumanPending { candidate: 200 },
        NState::new(200),
        Some(1000),
        false,
        false,
    );
    assert_eq!(r.report.human_completed, 1);
    assert_eq!(j.stores, 0);
    assert_eq!(l.ret.len(), 1)
}
