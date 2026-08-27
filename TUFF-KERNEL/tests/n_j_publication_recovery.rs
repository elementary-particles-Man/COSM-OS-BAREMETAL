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
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};
use storage::{
    j_guard::{JGuardError, JStateBackend, JWriteGuardState},
    n_j_publication::*,
    n_state::{NCrPolicy, NFactor, NState, NStateBackend, PendingMax},
};
type E = Rc<RefCell<Vec<String>>>;
fn log(e: &E, s: String) {
    e.borrow_mut().push(s)
}
fn copy(r: &NJPublicationRecord<u64, u64, u64, u32>) -> NJPublicationRecord<u64, u64, u64, u32> {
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
    NJPublicationRecord::new_prepared(*r.txn_id(), *r.n_key(), *r.j_key(), p, r.target_j_stamp())
}
fn r(
    t: u64,
    n: u64,
    j: u64,
    p: NPublicationKind<u32>,
    s: u64,
) -> NJPublicationRecord<u64, u64, u64, u32> {
    NJPublicationRecord::new_prepared(t, n, j, p, s)
}
fn pend(mut s: NState<u32>, x: u32) -> NState<u32> {
    s.append_verified_pending(
        x,
        NCrPolicy {
            factor: NFactor::N1,
            pending_max: PendingMax::new(5).unwrap(),
        },
    )
    .unwrap();
    s
}
struct L {
    out: Vec<NJPublicationRecord<u64, u64, u64, u32>>,
    ret: Vec<u64>,
    pf: bool,
    lf: bool,
    rf: bool,
    e: E,
}
impl NJPublicationJournal<u64, u64, u64, u32> for L {
    type Error = ();
    fn persist_prepared(&mut self, x: &NJPublicationRecord<u64, u64, u64, u32>) -> Result<(), ()> {
        log(&self.e, format!("journal_persist:{}", x.txn_id()));
        if self.pf {
            Err(())
        } else {
            self.out.push(copy(x));
            Ok(())
        }
    }
    fn load_outstanding(&self) -> Result<Vec<NJPublicationRecord<u64, u64, u64, u32>>, ()> {
        if self.lf {
            Err(())
        } else {
            Ok(self.out.iter().map(copy).collect())
        }
    }
    fn retire(&mut self, x: &u64) -> Result<(), ()> {
        log(&self.e, format!("journal_retire:{}", x));
        if self.rf {
            Err(())
        } else {
            self.ret.push(*x);
            self.out.retain(|z| z.txn_id() != x);
            Ok(())
        }
    }
}
struct N {
    m: BTreeMap<u64, NState<u32>>,
    loads: Cell<usize>,
    fail: Option<u64>,
    e: E,
}
impl NStateBackend<u64, u32> for N {
    type Error = ();
    fn load_state(&self, k: &u64) -> Result<NState<u32>, ()> {
        self.loads.set(self.loads.get() + 1);
        log(&self.e, format!("n_load:{}", k));
        if self.fail == Some(*k) {
            Err(())
        } else {
            Ok(self.m[k].clone())
        }
    }
    fn store_state(&mut self, _: &u64, _: &NState<u32>) -> Result<(), ()> {
        panic!("N08 recovery must not store N state")
    }
}
struct J {
    m: BTreeMap<u64, JWriteGuardState>,
    loads: Cell<usize>,
    stores: usize,
    lf: Option<u64>,
    sf: Option<u64>,
    e: E,
}
impl JStateBackend<u64> for J {
    fn load_state(&self, k: &u64) -> Result<JWriteGuardState, JGuardError> {
        self.loads.set(self.loads.get() + 1);
        log(&self.e, format!("j_load:{}", k));
        if self.lf == Some(*k) {
            Err(JGuardError::BackendError)
        } else {
            Ok(self.m[k])
        }
    }
    fn store_state(&mut self, k: &u64, s: JWriteGuardState) -> Result<(), JGuardError> {
        self.stores += 1;
        log(&self.e, format!("j_store:{}", k));
        if self.sf == Some(*k) {
            Err(JGuardError::BackendError)
        } else {
            self.m.insert(*k, s);
            Ok(())
        }
    }
}
struct O {
    calls: Vec<u32>,
    fail: bool,
    e: E,
}
impl RetainedOldReclaimer<u32> for O {
    type Error = ();
    fn reclaim_retained_old(&mut self, x: &u32) -> Result<(), ()> {
        self.calls.push(*x);
        log(&self.e, format!("old_reclaim:{}", x));
        if self.fail {
            Err(())
        } else {
            Ok(())
        }
    }
}
fn setup(
    rs: Vec<NJPublicationRecord<u64, u64, u64, u32>>,
    ns: Vec<(u64, NState<u32>)>,
    js: Vec<(u64, Option<u64>)>,
) -> (L, N, J, E) {
    let e = Rc::new(RefCell::new(Vec::new()));
    (
        L {
            out: rs,
            ret: vec![],
            pf: false,
            lf: false,
            rf: false,
            e: e.clone(),
        },
        N {
            m: ns.into_iter().collect(),
            loads: Cell::new(0),
            fail: None,
            e: e.clone(),
        },
        J {
            m: js
                .into_iter()
                .map(|(k, s)| {
                    (
                        k,
                        JWriteGuardState {
                            last_mutation_stamp: s,
                        },
                    )
                })
                .collect(),
            loads: Cell::new(0),
            stores: 0,
            lf: None,
            sf: None,
            e: e.clone(),
        },
        e,
    )
}
fn one(
    p: NPublicationKind<u32>,
    s: NState<u32>,
    stamp: Option<u64>,
) -> (NJPublicationRecoveryBatch<u64, u32>, J, L, E) {
    let (mut l, n, mut j, e) = setup(vec![r(1, 2, 3, p, 1000)], vec![(2, s)], vec![(3, stamp)]);
    let b = recover_outstanding_n_j_publications(&mut l, &n, &mut j).unwrap();
    (b, j, l, e)
}
fn ticket(fail: bool) -> (AutoCommitReclaimTicket<u64, u32>, L, O, E) {
    let (mut l, n, mut j, e) = setup(
        vec![r(
            1,
            2,
            3,
            NPublicationKind::AutoCommitted {
                candidate: 200,
                retained_old: 100,
            },
            1000,
        )],
        vec![(2, NState::new(200))],
        vec![(3, Some(1000))],
    );
    let t = recover_outstanding_n_j_publications(&mut l, &n, &mut j)
        .unwrap()
        .auto_reclaim_tickets
        .into_iter()
        .next()
        .unwrap();
    (
        t,
        l,
        O {
            calls: vec![],
            fail,
            e: e.clone(),
        },
        e,
    )
}
#[test]
fn n08_persist_failure_never_creates_prepared_token() {
    let e = Rc::new(RefCell::new(vec![]));
    let mut l = L {
        out: vec![],
        ret: vec![],
        pf: true,
        lf: false,
        rf: false,
        e,
    };
    match persist_n_j_publication_intent(
        &mut l,
        r(
            1,
            2,
            3,
            NPublicationKind::HumanPending { candidate: 7 },
            100,
        ),
    ) {
        Err(PrepareNJPublicationError::Persist { record, .. }) => {
            assert_eq!(*record.txn_id(), 1);
            assert_eq!(l.out.len(), 0)
        }
        _ => panic!(),
    }
}
#[test]
fn n08_persist_success_creates_prepared_token() {
    let e = Rc::new(RefCell::new(vec![]));
    let mut l = L {
        out: vec![],
        ret: vec![],
        pf: false,
        lf: false,
        rf: false,
        e,
    };
    let t = persist_n_j_publication_intent(
        &mut l,
        r(
            1,
            2,
            3,
            NPublicationKind::HumanPending { candidate: 7 },
            100,
        ),
    )
    .unwrap();
    assert_eq!(
        (
            *t.record().txn_id(),
            *t.record().n_key(),
            *t.record().j_key()
        ),
        (1, 2, 3)
    );
    assert_eq!(l.out.len(), 1)
}
#[test]
fn n08_unpublished_human_retires_without_touching_j() {
    let (b, j, l, e) = one(
        NPublicationKind::HumanPending { candidate: 200 },
        NState::new(100),
        None,
    );
    assert_eq!(b.report.unpublished_retired, 1);
    assert_eq!(j.loads.get(), 0);
    assert_eq!(l.ret, vec![1]);
    assert_eq!(*e.borrow(), vec!["n_load:2", "journal_retire:1"]);
}
#[test]
fn n08_unpublished_auto_retires_without_touching_j_or_old_reclaimer() {
    let (b, j, l, e) = one(
        NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        },
        NState::new(100),
        None,
    );
    assert!(b.auto_reclaim_tickets.is_empty() && l.out.is_empty());
    assert_eq!(j.loads.get(), 0);
    assert_eq!(*e.borrow(), vec!["n_load:2", "journal_retire:1"]);
}
#[test]
fn n08_human_referenced_with_no_j_stamp_catches_up_then_retires() {
    for x in [1000, 0] {
        let (mut l, n, mut j, _) = setup(
            vec![r(
                1,
                2,
                3,
                NPublicationKind::HumanPending { candidate: 200 },
                x,
            )],
            vec![(2, pend(NState::new(100), 200))],
            vec![(3, None)],
        );
        let b = recover_outstanding_n_j_publications(&mut l, &n, &mut j).unwrap();
        assert_eq!(b.report.human_completed, 1);
        assert_eq!(j.stores, 1);
        assert_eq!(j.m[&3].last_mutation_stamp, Some(x));
        assert!(l.out.is_empty());
    }
}
#[test]
fn n08_human_referenced_with_older_j_stamp_catches_up_then_retires() {
    let (b, j, _, e) = one(
        NPublicationKind::HumanPending { candidate: 200 },
        pend(NState::new(100), 200),
        Some(900),
    );
    assert_eq!(b.report.j_caught_up, 1);
    assert_eq!(j.m[&3].last_mutation_stamp, Some(1000));
    assert_eq!(
        *e.borrow(),
        vec!["n_load:2", "j_load:3", "j_store:3", "journal_retire:1"]
    );
}
#[test]
fn n08_human_referenced_with_equal_j_stamp_does_not_store_j() {
    let (b, j, _, e) = one(
        NPublicationKind::HumanPending { candidate: 200 },
        pend(NState::new(100), 200),
        Some(1000),
    );
    assert_eq!(b.report.j_already_covered, 1);
    assert_eq!(j.stores, 0);
    assert_eq!(
        *e.borrow(),
        vec!["n_load:2", "j_load:3", "journal_retire:1"]
    );
}
#[test]
fn n08_human_referenced_with_newer_j_stamp_never_regresses_j() {
    let (b, j, _, _) = one(
        NPublicationKind::HumanPending { candidate: 200 },
        pend(NState::new(100), 200),
        Some(1200),
    );
    assert_eq!(b.report.j_already_covered, 1);
    assert_eq!(j.m[&3].last_mutation_stamp, Some(1200));
}
#[test]
fn n08_pending_reference_counts_as_published() {
    let (b, j, l, _) = one(
        NPublicationKind::HumanPending { candidate: 200 },
        pend(NState::new(100), 200),
        Some(1000),
    );
    assert_eq!(b.report.human_completed, 1);
    assert_eq!(b.report.unpublished_retired, 0);
    assert_eq!(j.loads.get(), 1);
    assert!(l.out.is_empty())
}
#[test]
fn n08_committed_reference_counts_as_published() {
    let (b, j, l, e) = one(
        NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        },
        NState::new(200),
        Some(1000),
    );
    assert_eq!(b.auto_reclaim_tickets.len(), 1);
    assert_eq!(b.auto_reclaim_tickets[0].retained_old(), &100);
    assert_eq!(l.out.len(), 1);
    assert_eq!(j.loads.get(), 1);
    assert_eq!(*e.borrow(), vec!["n_load:2", "j_load:3"]);
}
#[test]
fn n08_n_load_failure_keeps_intent() {
    let (mut l, mut n, mut j, e) = setup(
        vec![r(
            1,
            2,
            3,
            NPublicationKind::HumanPending { candidate: 200 },
            1000,
        )],
        vec![(2, NState::new(200))],
        vec![(3, None)],
    );
    n.fail = Some(2);
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::NLoad { .. })
    ));
    assert_eq!(*e.borrow(), vec!["n_load:2"]);
    assert_eq!(l.out.len(), 1);
}
#[test]
fn n08_j_load_failure_keeps_intent() {
    let (mut l, n, mut j, e) = setup(
        vec![r(
            1,
            2,
            3,
            NPublicationKind::HumanPending { candidate: 200 },
            1000,
        )],
        vec![(2, pend(NState::new(100), 200))],
        vec![(3, None)],
    );
    j.lf = Some(3);
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::JLoad { .. })
    ));
    assert_eq!(*e.borrow(), vec!["n_load:2", "j_load:3"]);
    assert_eq!(l.out.len(), 1);
}
#[test]
fn n08_j_store_failure_keeps_intent() {
    let (mut l, n, mut j, e) = setup(
        vec![r(
            1,
            2,
            3,
            NPublicationKind::HumanPending { candidate: 200 },
            1000,
        )],
        vec![(2, pend(NState::new(100), 200))],
        vec![(3, Some(900))],
    );
    j.sf = Some(3);
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::JStore { .. })
    ));
    assert_eq!(j.m[&3].last_mutation_stamp, Some(900));
    assert_eq!(*e.borrow(), vec!["n_load:2", "j_load:3", "j_store:3"]);
}
#[test]
fn n08_human_retire_failure_keeps_record_identity() {
    let (mut l, n, mut j, e) = setup(
        vec![r(
            1,
            2,
            3,
            NPublicationKind::HumanPending { candidate: 200 },
            1000,
        )],
        vec![(2, pend(NState::new(100), 200))],
        vec![(3, Some(1000))],
    );
    l.rf = true;
    assert!(matches!(
        recover_outstanding_n_j_publications(&mut l, &n, &mut j),
        Err(NJPublicationRecoveryError::RetireHuman { .. })
    ));
    assert_eq!(l.out.len(), 1);
    assert_eq!(
        *e.borrow(),
        vec!["n_load:2", "j_load:3", "journal_retire:1"]
    );
}
#[test]
fn n08_auto_referenced_returns_reclaim_ticket_without_retiring_intent() {
    let (b, _, l, e) = one(
        NPublicationKind::AutoCommitted {
            candidate: 200,
            retained_old: 100,
        },
        NState::new(200),
        Some(1000),
    );
    assert_eq!(b.auto_reclaim_tickets.len(), 1);
    assert_eq!(l.out.len(), 1);
    assert!(l.ret.is_empty() && !e.borrow().iter().any(|x| x.starts_with("journal_retire")))
}
#[test]
fn n08_auto_reclaim_success_reclaims_old_then_retires_intent() {
    let (t, mut l, mut o, e) = ticket(false);
    e.borrow_mut().clear();
    finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut l, &mut o, t).unwrap();
    assert_eq!(o.calls, vec![100]);
    assert_eq!(*e.borrow(), vec!["old_reclaim:100", "journal_retire:1"]);
    assert!(l.out.is_empty())
}
#[test]
fn n08_auto_reclaim_failure_does_not_retire_intent() {
    let (t, mut l, mut o, e) = ticket(false);
    o.fail = true;
    e.borrow_mut().clear();
    assert!(matches!(
        finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut l, &mut o, t),
        Err(AutoCommitReclaimFinalizeError::Reclaim { .. })
    ));
    assert_eq!(*e.borrow(), vec!["old_reclaim:100"]);
    assert!(l.out.len() == 1 && l.ret.is_empty())
}
#[test]
fn n08_auto_journal_retire_failure_after_reclaim_preserves_ticket_for_retry() {
    let (t, mut l, mut o, e) = ticket(false);
    l.rf = true;
    e.borrow_mut().clear();
    assert!(matches!(
        finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut l, &mut o, t),
        Err(AutoCommitReclaimFinalizeError::Retire { .. })
    ));
    assert_eq!(*e.borrow(), vec!["old_reclaim:100", "journal_retire:1"]);
    assert_eq!(l.out.len(), 1)
}
#[test]
fn n08_auto_reclaim_retry_is_safe_with_idempotent_reclaimer() {
    let (t, mut l, mut o, _) = ticket(false);
    l.rf = true;
    let e =
        finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut l, &mut o, t).unwrap_err();
    let t = match e {
        AutoCommitReclaimFinalizeError::Retire { ticket, .. } => ticket,
        _ => panic!(),
    };
    l.rf = false;
    finalize_auto_commit_reclaim::<u64, u64, u64, u32, _, _>(&mut l, &mut o, t).unwrap();
    assert_eq!(o.calls, vec![100, 100]);
    assert!(l.out.is_empty())
}
#[test]
fn n08_mixed_unpublished_human_and_auto_report_counts_are_correct() {
    let rs = vec![
        r(
            11,
            21,
            31,
            NPublicationKind::HumanPending { candidate: 201 },
            1000,
        ),
        r(
            12,
            22,
            32,
            NPublicationKind::HumanPending { candidate: 202 },
            1000,
        ),
        r(
            13,
            23,
            33,
            NPublicationKind::AutoCommitted {
                candidate: 203,
                retained_old: 103,
            },
            1000,
        ),
    ];
    let (mut l, n, mut j, e) = setup(
        rs,
        vec![
            (21, NState::new(101)),
            (22, pend(NState::new(102), 202)),
            (23, NState::new(203)),
        ],
        vec![(31, None), (32, Some(900)), (33, Some(1000))],
    );
    let b = recover_outstanding_n_j_publications(&mut l, &n, &mut j).unwrap();
    assert_eq!(
        (
            b.report.unpublished_retired,
            b.report.human_completed,
            b.report.j_caught_up,
            b.report.j_already_covered
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(b.auto_reclaim_tickets[0].retained_old(), &103);
    assert_eq!(l.ret, vec![11, 12]);
    assert_eq!(
        l.out.iter().map(|x| *x.txn_id()).collect::<Vec<_>>(),
        vec![13]
    );
    assert_eq!(
        *e.borrow(),
        vec![
            "n_load:21",
            "journal_retire:11",
            "n_load:22",
            "j_load:32",
            "j_store:32",
            "journal_retire:12",
            "n_load:23",
            "j_load:33"
        ]
    );
}
