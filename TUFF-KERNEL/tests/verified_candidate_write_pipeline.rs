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
    n_j_publication::{NJPublicationJournal, NJPublicationRecord, NPublicationKind},
    n_mode::NModePolicy,
    n_state::{NCrPolicy, NFactor, NState, NStateBackend, PendingMax},
    verified_candidate::{
        CandidateReclaimer, CandidateRecoveryCatalog, VerifiedCandidate, VerifiedCandidateProducer,
    },
};
type Events = Rc<RefCell<Vec<&'static str>>>;
fn ctx(p: SecPermission) -> (UserSec, ExecSec, SecId) {
    let a = create_test_authority();
    let id = SecId(10);
    let mut u = UserSec::empty();
    let mut e = ExecSec::empty();
    u.mutate(id, p, &a).unwrap();
    e.mutate(id, p, &a).unwrap();
    (u, e, id)
}
fn hp(f: NFactor) -> NCrPolicy {
    NCrPolicy {
        factor: f,
        pending_max: PendingMax::new(5).unwrap(),
    }
}
fn ap(f: NFactor) -> NAutoCommitPolicy {
    NAutoCommitPolicy { factor: f }
}
fn jp() -> JWriteGuardPolicy {
    JWriteGuardPolicy {
        enabled: true,
        guard_window_seconds: 300,
    }
}
struct Clock {
    now: u64,
    calls: Cell<usize>,
    events: Option<Events>,
}
impl JClock for Clock {
    fn now_seconds(&self) -> Result<u64, JGuardError> {
        self.calls.set(self.calls.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("clock")
        }
        Ok(self.now)
    }
}
struct JB {
    state: RefCell<JWriteGuardState>,
    loads: Cell<usize>,
    stores: Cell<usize>,
    fail: bool,
    events: Option<Events>,
}
impl JStateBackend<u64> for JB {
    fn load_state(&self, _: &u64) -> Result<JWriteGuardState, JGuardError> {
        self.loads.set(self.loads.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("j_load")
        }
        Ok(*self.state.borrow())
    }
    fn store_state(&mut self, _: &u64, s: JWriteGuardState) -> Result<(), JGuardError> {
        self.stores.set(self.stores.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("j_store")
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
    events: Option<Events>,
}
impl NStateBackend<u64, u32> for NB {
    type Error = &'static str;
    fn load_state(&self, _: &u64) -> Result<NState<u32>, Self::Error> {
        self.loads.set(self.loads.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("n_load")
        }
        Ok(self.state.borrow().clone())
    }
    fn store_state(&mut self, _: &u64, s: &NState<u32>) -> Result<(), Self::Error> {
        self.stores.set(self.stores.get() + 1);
        if let Some(e) = &self.events {
            e.borrow_mut().push("n_store")
        }
        if self.fail {
            Err("n_store")
        } else {
            *self.state.borrow_mut() = s.clone();
            Ok(())
        }
    }
}
struct Producer {
    calls: usize,
    fail: bool,
    next_set_id: u32,
    next_recovery_id: u64,
    last_payload: Option<Vec<u8>>,
    received_factors: Vec<NFactor>,
    events: Option<Events>,
}
impl VerifiedCandidateProducer<Vec<u8>, u32, u64> for Producer {
    type Error = &'static str;
    fn prepare_verified_candidate(
        &mut self,
        payload: Vec<u8>,
        factor: NFactor,
    ) -> Result<VerifiedCandidate<u32, u64>, Self::Error> {
        self.calls += 1;
        self.last_payload = Some(payload);
        self.received_factors.push(factor);
        if let Some(e) = &self.events {
            e.borrow_mut().push("producer")
        }
        if self.fail {
            Err("producer")
        } else {
            Ok(VerifiedCandidate::from_verified_parts(
                self.next_set_id,
                self.next_recovery_id,
            ))
        }
    }
}
struct Catalog {
    retire_calls: Vec<u64>,
    fail_retire: bool,
    events: Option<Events>,
}
impl CandidateRecoveryCatalog<u32, u64> for Catalog {
    type Error = &'static str;
    fn load_outstanding(&self) -> Result<Vec<VerifiedCandidate<u32, u64>>, Self::Error> {
        Ok(Vec::new())
    }
    fn retire(&mut self, id: &u64) -> Result<(), Self::Error> {
        self.retire_calls.push(*id);
        if let Some(e) = &self.events {
            e.borrow_mut().push("retire")
        }
        if self.fail_retire {
            Err("retire")
        } else {
            Ok(())
        }
    }
}
struct Reclaimer {
    calls: Vec<(u32, u64)>,
    fail_reclaim: bool,
    events: Option<Events>,
}

struct Journal {
    records: Vec<NJPublicationRecord<u64, u64, u64, u32>>,
    events: Option<Events>,
}
impl NJPublicationJournal<u64, u64, u64, u32> for Journal {
    type Error = &'static str;
    fn persist_prepared(
        &mut self,
        r: &NJPublicationRecord<u64, u64, u64, u32>,
    ) -> Result<(), Self::Error> {
        if let Some(events) = &self.events {
            events.borrow_mut().push("publication_persist");
        }
        let publication = match r.publication() {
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
        self.records.push(NJPublicationRecord::new_prepared(
            *r.txn_id(),
            *r.n_key(),
            *r.j_key(),
            publication,
            r.target_j_stamp(),
        ));
        Ok(())
    }
    fn load_outstanding(
        &self,
    ) -> Result<Vec<NJPublicationRecord<u64, u64, u64, u32>>, Self::Error> {
        Ok(self
            .records
            .iter()
            .map(|r| {
                NJPublicationRecord::new_prepared(
                    *r.txn_id(),
                    *r.n_key(),
                    *r.j_key(),
                    match r.publication() {
                        NPublicationKind::HumanPending { candidate } => {
                            NPublicationKind::HumanPending {
                                candidate: *candidate,
                            }
                        }
                        NPublicationKind::AutoCommitted {
                            candidate,
                            retained_old,
                        } => NPublicationKind::AutoCommitted {
                            candidate: *candidate,
                            retained_old: *retained_old,
                        },
                    },
                    r.target_j_stamp(),
                )
            })
            .collect())
    }
    fn retire(&mut self, txn: &u64) -> Result<(), Self::Error> {
        if let Some(events) = &self.events {
            events.borrow_mut().push("publication_retire");
        }
        self.records.retain(|r| r.txn_id() != txn);
        Ok(())
    }
}
impl CandidateReclaimer<u32, u64> for Reclaimer {
    type Error = &'static str;
    fn reclaim_unreferenced(&mut self, c: &VerifiedCandidate<u32, u64>) -> Result<(), Self::Error> {
        self.calls.push((*c.set_id(), *c.recovery_id()));
        if let Some(e) = &self.events {
            e.borrow_mut().push("reclaim")
        }
        if self.fail_reclaim {
            Err("reclaim")
        } else {
            Ok(())
        }
    }
}
fn jb(stamp: Option<u64>, fail: bool, events: Option<Events>) -> JB {
    JB {
        state: RefCell::new(JWriteGuardState {
            last_mutation_stamp: stamp,
        }),
        loads: Cell::new(0),
        stores: Cell::new(0),
        fail,
        events,
    }
}
fn nb(state: NState<u32>, fail: bool, events: Option<Events>) -> NB {
    NB {
        state: RefCell::new(state),
        loads: Cell::new(0),
        stores: Cell::new(0),
        fail,
        events,
    }
}
fn producer(fail: bool, events: Option<Events>) -> Producer {
    Producer {
        calls: 0,
        fail,
        next_set_id: 200,
        next_recovery_id: 900,
        last_payload: None,
        received_factors: Vec::new(),
        events,
    }
}
fn cat(fail: bool, events: Option<Events>) -> Catalog {
    Catalog {
        retire_calls: Vec::new(),
        fail_retire: fail,
        events,
    }
}
fn rec(fail: bool, events: Option<Events>) -> Reclaimer {
    Reclaimer {
        calls: Vec::new(),
        fail_reclaim: fail,
        events,
    }
}
type R = LogicalOutcome<
    Result<
        VerifiedNModeWriteSuccess<u64, u32, &'static str, u64, &'static str>,
        VerifiedNModeWritePipelineError<
            u64,
            u32,
            u64,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
        >,
    >,
>;
fn exec(
    mode: NModePolicy,
    perm: SecPermission,
    j: &mut JB,
    n: &mut NB,
    p: &mut Producer,
    c: &mut Catalog,
    r: &mut Reclaimer,
    incoming: &[u8],
    read: impl FnOnce() -> Result<Option<Vec<u8>>, ()>,
) -> R {
    let (u, e, id) = ctx(perm);
    let sc = LogicalIoSecurityContext { user: &u, exec: &e };
    let clock = Clock {
        now: 1000,
        calls: Cell::new(0),
        events: j.events.clone(),
    };
    let mut journal = Journal {
        records: Vec::new(),
        events: j.events.clone(),
    };
    LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
        &sc,
        id,
        FolderMutationPolicy::Normal,
        &jp(),
        &1,
        mode,
        &2,
        &clock,
        j,
        n,
        1,
        &mut journal,
        p,
        c,
        r,
        incoming,
        read,
    )
}
fn success(
    mode: NModePolicy,
    events: Events,
    jfail: bool,
    nfail: bool,
    cfail: bool,
    rfail: bool,
) -> (R, NB, Producer, Catalog, Reclaimer) {
    let mut j = jb(None, jfail, Some(events.clone()));
    let mut n = nb(NState::new(100), nfail, Some(events.clone()));
    let mut p = producer(false, Some(events.clone()));
    let mut c = cat(cfail, Some(events.clone()));
    let mut r = rec(rfail, Some(events.clone()));
    let x = exec(
        mode,
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    (x, n, p, c, r)
}
#[test]
fn n07_s_denied_never_creates_verified_candidate() {
    for perm in [SecPermission::Deny, SecPermission::ReadOnly] {
        for mode in [
            NModePolicy::HumanCr(hp(NFactor::N1)),
            NModePolicy::AutoCommit(ap(NFactor::N1)),
        ] {
            let mut j = jb(None, false, None);
            let mut n = nb(NState::new(100), false, None);
            let mut p = producer(false, None);
            let mut c = cat(false, None);
            let mut r = rec(false, None);
            let x = exec(
                mode,
                perm,
                &mut j,
                &mut n,
                &mut p,
                &mut c,
                &mut r,
                b"x",
                || panic!(),
            );
            assert_eq!(x, LogicalOutcome::SuppressedNoMutation);
            assert_eq!(j.loads.get(), 0);
            assert_eq!(j.stores.get(), 0);
            assert_eq!(n.loads.get(), 0);
            assert_eq!(n.stores.get(), 0);
            assert_eq!(p.calls, 0);
            assert!(r.calls.is_empty());
            assert!(c.retire_calls.is_empty());
        }
    }
}
#[test]
fn n07_j_guarded_never_creates_verified_candidate() {
    for mode in [
        NModePolicy::HumanCr(hp(NFactor::N1)),
        NModePolicy::AutoCommit(ap(NFactor::N1)),
    ] {
        let mut j = jb(Some(999), false, None);
        let mut n = nb(NState::new(100), false, None);
        let mut p = producer(false, None);
        let mut c = cat(false, None);
        let mut r = rec(false, None);
        let x = exec(
            mode,
            SecPermission::ReadWrite,
            &mut j,
            &mut n,
            &mut p,
            &mut c,
            &mut r,
            b"x",
            || Ok(None),
        );
        assert!(matches!(
            x,
            LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::JGuarded(_)))
        ));
        assert_eq!(j.loads.get(), 1);
        assert_eq!(j.stores.get(), 0);
        assert_eq!(n.loads.get(), 0);
        assert_eq!(p.calls, 0);
    }
}
#[test]
fn n07_human_cr_required_stops_before_candidate_creation() {
    let mut s = NState::new(100);
    for i in 0..5 {
        s.append_verified_pending(i, hp(NFactor::N1)).unwrap();
    }
    let mut j = jb(None, false, None);
    let mut n = nb(s, false, None);
    let mut p = producer(false, None);
    let mut c = cat(false, None);
    let mut r = rec(false, None);
    let x = exec(
        NModePolicy::HumanCr(hp(NFactor::N1)),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::NCrRequired))
    ));
    assert_eq!(p.calls, 0);
    assert_eq!(n.stores.get(), 0);
    assert_eq!(j.stores.get(), 0);
}
#[test]
fn n07_auto_pending_conflict_stops_before_candidate_creation() {
    let mut s = NState::new(100);
    s.append_verified_pending(150, hp(NFactor::N1)).unwrap();
    let mut j = jb(None, false, None);
    let mut n = nb(s, false, None);
    let mut p = producer(false, None);
    let mut c = cat(false, None);
    let mut r = rec(false, None);
    let x = exec(
        NModePolicy::AutoCommit(ap(NFactor::N1)),
        SecPermission::ReadWrite,
        &mut j,
        &mut n,
        &mut p,
        &mut c,
        &mut r,
        b"x",
        || Ok(None),
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::NStateError(
            storage::n_state::NStateError::StateCorrupt
        )))
    ));
    assert_eq!(p.calls, 0);
    assert_eq!(n.stores.get(), 0);
}
#[test]
fn n07_producer_failure_performs_no_n_or_recovery_mutation() {
    for mode in [
        NModePolicy::HumanCr(hp(NFactor::N1)),
        NModePolicy::AutoCommit(ap(NFactor::N1)),
    ] {
        let mut j = jb(None, false, None);
        let mut n = nb(NState::new(100), false, None);
        let before = n.state.borrow().clone();
        let mut p = producer(true, None);
        let mut c = cat(false, None);
        let mut r = rec(false, None);
        let x = exec(
            mode,
            SecPermission::ReadWrite,
            &mut j,
            &mut n,
            &mut p,
            &mut c,
            &mut r,
            b"x",
            || Ok(None),
        );
        assert!(matches!(
            x,
            LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::ProducerFailed(
                "producer"
            )))
        ));
        assert_eq!(p.calls, 1);
        assert_eq!(*n.state.borrow(), before);
        assert_eq!(n.stores.get(), 0);
        assert_eq!(j.stores.get(), 0);
        assert!(r.calls.is_empty());
        assert!(c.retire_calls.is_empty());
    }
}
#[test]
fn n07_human_success_publishes_pending_then_j_then_retires_marker() {
    let e = Rc::new(RefCell::new(Vec::new()));
    let (x, n, _, c, r) = success(
        NModePolicy::HumanCr(hp(NFactor::N1)),
        e.clone(),
        false,
        false,
        false,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::HumanPendingRegistered {
            recovery: RecoveryMarkerStatus::Retired,
            publication: PublicationIntentStatus::Retired
        }))
    ));
    assert_eq!(*n.state.borrow().committed(), 100);
    assert_eq!(n.state.borrow().pending(), &[200]);
    assert_eq!(c.retire_calls, vec![900]);
    assert!(r.calls.is_empty());
    assert_eq!(
        &*e.borrow(),
        &[
            "j_load",
            "clock",
            "n_load",
            "producer",
            "publication_persist",
            "n_store",
            "j_store",
            "retire",
            "publication_retire",
        ]
    );
}
#[test]
fn n07_auto_success_commits_new_then_j_then_retires_marker() {
    let e = Rc::new(RefCell::new(Vec::new()));
    let (x, n, _, c, r) = success(
        NModePolicy::AutoCommit(ap(NFactor::N1)),
        e.clone(),
        false,
        false,
        false,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::AutoCommitted {
            reclaim: ticket,
            recovery: RecoveryMarkerStatus::Retired
        }))
    ));
    assert_eq!(*n.state.borrow().committed(), 200);
    assert!(n.state.borrow().pending().is_empty());
    assert_eq!(c.retire_calls, vec![900]);
    assert!(r.calls.is_empty());
    assert_eq!(
        &*e.borrow(),
        &[
            "j_load",
            "clock",
            "n_load",
            "producer",
            "publication_persist",
            "n_store",
            "j_store",
            "retire",
        ]
    );
}
#[test]
fn n07_human_n_store_failure_reclaims_unreferenced_candidate_then_retires_marker() {
    let e = Rc::new(RefCell::new(Vec::new()));
    let (x, n, _, c, r) = success(
        NModePolicy::HumanCr(hp(NFactor::N1)),
        e.clone(),
        false,
        true,
        false,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::NStoreFailed {
            cleanup: UnreferencedCandidateCleanup::Abandoned,
            ..
        }))
    ));
    assert_eq!(*n.state.borrow().committed(), 100);
    assert!(n.state.borrow().pending().is_empty());
    assert_eq!(r.calls, vec![(200, 900)]);
    assert_eq!(c.retire_calls, vec![900]);
    assert_eq!(
        &e.borrow()[3..],
        &[
            "producer",
            "publication_persist",
            "n_store",
            "reclaim",
            "retire"
        ]
    );
}
#[test]
fn n07_auto_n_store_failure_reclaims_unreferenced_candidate_then_retires_marker() {
    let e = Rc::new(RefCell::new(Vec::new()));
    let (x, n, _, c, r) = success(
        NModePolicy::AutoCommit(ap(NFactor::N1)),
        e,
        false,
        true,
        false,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::NStoreFailed {
            cleanup: UnreferencedCandidateCleanup::Abandoned,
            ..
        }))
    ));
    assert_eq!(*n.state.borrow().committed(), 100);
    assert!(n.state.borrow().pending().is_empty());
    assert_eq!(r.calls, vec![(200, 900)]);
    assert_eq!(c.retire_calls, vec![900]);
}
#[test]
fn n07_n_store_failure_reclaim_error_leaves_marker_for_retry() {
    let (x, n, _, c, r) = success(
        NModePolicy::HumanCr(hp(NFactor::N1)),
        Rc::new(RefCell::new(Vec::new())),
        false,
        true,
        false,
        true,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::NStoreFailed {
            cleanup: UnreferencedCandidateCleanup::RecoveryPending(
                storage::verified_candidate::CandidateAbandonError::Reclaim { .. }
            ),
            ..
        }))
    ));
    assert_eq!(*n.state.borrow().committed(), 100);
    assert!(c.retire_calls.is_empty());
    assert_eq!(r.calls, vec![(200, 900)]);
}
#[test]
fn n07_n_store_failure_retire_error_keeps_candidate_identity_after_reclaim() {
    let (x, _, _, c, r) = success(
        NModePolicy::AutoCommit(ap(NFactor::N1)),
        Rc::new(RefCell::new(Vec::new())),
        false,
        true,
        true,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(VerifiedNModeWritePipelineError::NStoreFailed {
            cleanup: UnreferencedCandidateCleanup::RecoveryPending(
                storage::verified_candidate::CandidateAbandonError::Retire { .. }
            ),
            ..
        }))
    ));
    assert_eq!(r.calls, vec![(200, 900)]);
    assert_eq!(c.retire_calls, vec![900]);
}
#[test]
fn n07_human_j_store_failure_keeps_recovery_marker_and_never_reclaims() {
    let (x, n, _, c, r) = success(
        NModePolicy::HumanCr(hp(NFactor::N1)),
        Rc::new(RefCell::new(Vec::new())),
        true,
        false,
        false,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::JStoreFailedAfterNPublished {
                recovery_id: 900,
                published: PublishedNModeState::HumanPendingRegistered,
                ..
            }
        ))
    ));
    assert_eq!(n.state.borrow().pending(), &[200]);
    assert!(r.calls.is_empty());
    assert!(c.retire_calls.is_empty());
}
#[test]
fn n07_auto_j_store_failure_keeps_new_committed_and_old_retained() {
    let (x, n, _, c, r) = success(
        NModePolicy::AutoCommit(ap(NFactor::N1)),
        Rc::new(RefCell::new(Vec::new())),
        true,
        false,
        false,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Err(
            VerifiedNModeWritePipelineError::JStoreFailedAfterNPublished {
                recovery_id: 900,
                published: PublishedNModeState::AutoCommitted { retained_old: 100 },
                ..
            }
        ))
    ));
    assert_eq!(*n.state.borrow().committed(), 200);
    assert!(n.state.borrow().pending().is_empty());
    assert!(r.calls.is_empty());
    assert!(c.retire_calls.is_empty());
}
#[test]
fn n07_marker_retire_failure_after_human_n_and_j_is_logical_success() {
    let (x, n, _, c, r) = success(
        NModePolicy::HumanCr(hp(NFactor::N1)),
        Rc::new(RefCell::new(Vec::new())),
        false,
        false,
        true,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::HumanPendingRegistered {
            recovery: RecoveryMarkerStatus::Deferred {
                error: "retire",
                recovery_id: 900
            },
            publication: _
        }))
    ));
    assert_eq!(n.state.borrow().pending(), &[200]);
    assert_eq!(c.retire_calls, vec![900]);
    assert!(r.calls.is_empty());
}
#[test]
fn n07_marker_retire_failure_after_auto_n_and_j_is_logical_success() {
    let (x, n, _, c, r) = success(
        NModePolicy::AutoCommit(ap(NFactor::N1)),
        Rc::new(RefCell::new(Vec::new())),
        false,
        false,
        true,
        false,
    );
    assert!(matches!(
        x,
        LogicalOutcome::Forwarded(Ok(VerifiedNModeWriteSuccess::AutoCommitted {
            reclaim: _,
            recovery: RecoveryMarkerStatus::Deferred {
                error: "retire",
                recovery_id: 900
            },
            ..
        }))
    ));
    assert_eq!(*n.state.borrow().committed(), 200);
    assert_eq!(c.retire_calls, vec![900]);
    assert!(r.calls.is_empty());
}
#[test]
fn n07_append_only_payload_reaches_verified_producer_once_in_each_mode() {
    for mode in [
        NModePolicy::HumanCr(hp(NFactor::N1)),
        NModePolicy::AutoCommit(ap(NFactor::N1)),
    ] {
        let mut j = jb(None, false, None);
        let mut n = nb(NState::new(100), false, None);
        let mut p = producer(false, None);
        let mut c = cat(false, None);
        let mut r = rec(false, None);
        let (u, e, id) = ctx(SecPermission::ReadWrite);
        let sc = LogicalIoSecurityContext { user: &u, exec: &e };
        let clock = Clock {
            now: 1000,
            calls: Cell::new(0),
            events: None,
        };
        let mut journal = Journal {
            records: Vec::new(),
            events: None,
        };
        let x = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
            &sc,
            id,
            FolderMutationPolicy::AppendOnly,
            &jp(),
            &1,
            mode,
            &2,
            &clock,
            &mut j,
            &mut n,
            1,
            &mut journal,
            &mut p,
            &mut c,
            &mut r,
            b"DEF",
            || Ok(Some(b"ABC".to_vec())),
        );
        assert!(matches!(x, LogicalOutcome::Forwarded(Ok(_))));
        assert_eq!(p.calls, 1);
        assert_eq!(p.last_payload.as_deref(), Some(b"ABCDEF".as_slice()));
    }
}
#[test]
fn n07_producer_receives_n_factor_without_replica_conversion() {
    for factor in [NFactor::N1, NFactor::N2, NFactor::N3] {
        for mode in [
            NModePolicy::HumanCr(hp(factor)),
            NModePolicy::AutoCommit(ap(factor)),
        ] {
            let mut j = jb(None, false, None);
            let mut n = nb(NState::new(100), false, None);
            let mut p = producer(false, None);
            let mut c = cat(false, None);
            let mut r = rec(false, None);
            let (u, e, id) = ctx(SecPermission::ReadWrite);
            let sc = LogicalIoSecurityContext { user: &u, exec: &e };
            let clock = Clock {
                now: 1000,
                calls: Cell::new(0),
                events: None,
            };
            let mut journal = Journal {
                records: Vec::new(),
                events: None,
            };
            let x = LogicalIoBoundary::execute_j_n_mode_verified_secured_write(
                &sc,
                id,
                FolderMutationPolicy::Normal,
                &jp(),
                &1,
                mode,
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
            assert!(matches!(x, LogicalOutcome::Forwarded(Ok(_))));
            assert_eq!(p.received_factors, vec![factor]);
        }
    }
}
