#![cfg(not(target_os = "uefi"))]
extern crate alloc;
pub mod storage {
    pub mod n_state {
        include!("../src/storage/n_state.rs");
    }
    pub mod verified_candidate {
        include!("../src/storage/verified_candidate.rs");
    }
}
use alloc::vec;
use storage::n_state::NFactor;
use storage::verified_candidate::*;

#[derive(Default)]
struct Cat {
    items: Vec<VerifiedCandidate<u32, u64>>,
    retired: Vec<u64>,
    load_err: bool,
    retire_err: bool,
}
impl CandidateRecoveryCatalog<u32, u64> for Cat {
    type Error = &'static str;
    fn load_outstanding(&self) -> Result<Vec<VerifiedCandidate<u32, u64>>, Self::Error> {
        if self.load_err {
            Err("load")
        } else {
            Ok(self
                .items
                .iter()
                .map(|c| VerifiedCandidate::from_verified_parts(*c.set_id(), *c.recovery_id()))
                .collect())
        }
    }
    fn retire(&mut self, id: &u64) -> Result<(), Self::Error> {
        if self.retire_err {
            Err("retire")
        } else {
            self.retired.push(*id);
            Ok(())
        }
    }
}
struct Res {
    yes: Vec<u32>,
    err: bool,
    events: std::cell::RefCell<Vec<&'static str>>,
}
impl CandidateReferenceResolver<u32> for Res {
    type Error = &'static str;
    fn is_referenced(&self, id: &u32) -> Result<bool, Self::Error> {
        self.events.borrow_mut().push("reference");
        if self.err {
            Err("reference")
        } else {
            Ok(self.yes.contains(id))
        }
    }
}
struct Rec {
    ids: Vec<u64>,
    err: bool,
    events: std::cell::RefCell<Vec<&'static str>>,
}
impl CandidateReclaimer<u32, u64> for Rec {
    type Error = &'static str;
    fn reclaim_unreferenced(&mut self, c: &VerifiedCandidate<u32, u64>) -> Result<(), Self::Error> {
        self.events.borrow_mut().push("reclaim");
        self.ids.push(*c.recovery_id());
        if self.err {
            Err("reclaim")
        } else {
            Ok(())
        }
    }
}
fn c(s: u32, r: u64) -> VerifiedCandidate<u32, u64> {
    VerifiedCandidate::from_verified_parts(s, r)
}
fn cat() -> Cat {
    Cat {
        items: vec![c(1, 10)],
        ..Default::default()
    }
}
fn res(yes: Vec<u32>) -> Res {
    Res {
        yes,
        err: false,
        events: std::cell::RefCell::new(Vec::new()),
    }
}
fn rec() -> Rec {
    Rec {
        ids: Vec::new(),
        err: false,
        events: std::cell::RefCell::new(Vec::new()),
    }
}

#[test]
fn candidate_accessors_preserve_set_and_recovery_identity() {
    let x = c(7, 9);
    assert_eq!((*x.set_id(), *x.recovery_id()), (7, 9));
}
#[test]
fn finalize_referenced_retires_record_without_reclaim() {
    let mut x = cat();
    finalize_referenced_candidate(&mut x, c(1, 10)).unwrap();
    assert_eq!(x.retired, vec![10]);
}
#[test]
fn finalize_referenced_retire_failure_returns_candidate_identity() {
    let mut x = cat();
    x.retire_err = true;
    let e = finalize_referenced_candidate(&mut x, c(3, 4)).unwrap_err();
    match e {
        CandidateFinalizeError::Retire { candidate, .. } => assert_eq!(*candidate.set_id(), 3),
    }
}
#[test]
fn abandon_unreferenced_reclaims_then_retires() {
    let mut x = cat();
    let mut r = rec();
    abandon_unreferenced_candidate(&mut x, &mut r, c(1, 10)).unwrap();
    assert_eq!(r.ids, vec![10]);
    assert_eq!(x.retired, vec![10]);
}
#[test]
fn abandon_reclaim_failure_does_not_retire() {
    let mut x = cat();
    let mut r = rec();
    r.err = true;
    assert!(matches!(
        abandon_unreferenced_candidate(&mut x, &mut r, c(1, 10)),
        Err(CandidateAbandonError::Reclaim { .. })
    ));
    assert!(x.retired.is_empty());
}
#[test]
fn abandon_retire_failure_preserves_candidate_for_retry() {
    let mut x = cat();
    x.retire_err = true;
    let mut r = rec();
    assert!(matches!(
        abandon_unreferenced_candidate(&mut x, &mut r, c(1, 10)),
        Err(CandidateAbandonError::Retire { .. })
    ));
    assert_eq!(r.ids, vec![10]);
}
#[test]
fn recovery_empty_catalog_returns_zero_report() {
    let mut x = Cat::default();
    let q = res(vec![]);
    let mut r = rec();
    assert_eq!(
        recover_outstanding_candidates(&mut x, &q, &mut r).unwrap(),
        CandidateRecoveryReport {
            referenced_retired: 0,
            unreferenced_reclaimed: 0
        }
    );
}
#[test]
fn recovery_referenced_candidate_retires_without_reclaim() {
    let mut x = cat();
    let q = res(vec![1]);
    let mut r = rec();
    recover_outstanding_candidates(&mut x, &q, &mut r).unwrap();
    assert!(r.ids.is_empty());
    assert_eq!(x.retired, vec![10]);
}
#[test]
fn recovery_unreferenced_candidate_reclaims_then_retires() {
    let mut x = cat();
    let q = res(vec![]);
    let mut r = rec();
    recover_outstanding_candidates(&mut x, &q, &mut r).unwrap();
    assert_eq!(q.events.borrow().as_slice(), ["reference"]);
    assert_eq!(r.ids, vec![10]);
}
#[test]
fn recovery_reference_error_does_not_reclaim_or_retire_current_candidate() {
    let mut x = cat();
    let mut q = res(vec![]);
    q.err = true;
    let mut r = rec();
    assert!(matches!(
        recover_outstanding_candidates(&mut x, &q, &mut r),
        Err(CandidateRecoveryError::Reference { .. })
    ));
    assert!(r.ids.is_empty());
    assert!(x.retired.is_empty());
}
#[test]
fn recovery_reclaim_error_does_not_retire_current_candidate() {
    let mut x = cat();
    let q = res(vec![]);
    let mut r = rec();
    r.err = true;
    assert!(matches!(
        recover_outstanding_candidates(&mut x, &q, &mut r),
        Err(CandidateRecoveryError::Reclaim { .. })
    ));
    assert!(x.retired.is_empty());
}
#[test]
fn recovery_referenced_retire_error_returns_candidate() {
    let mut x = cat();
    x.retire_err = true;
    let q = res(vec![1]);
    let mut r = rec();
    assert!(matches!(
        recover_outstanding_candidates(&mut x, &q, &mut r),
        Err(CandidateRecoveryError::RetireReferenced { .. })
    ));
}
#[test]
fn recovery_reclaimed_retire_error_returns_candidate() {
    let mut x = cat();
    x.retire_err = true;
    let q = res(vec![]);
    let mut r = rec();
    assert!(matches!(
        recover_outstanding_candidates(&mut x, &q, &mut r),
        Err(CandidateRecoveryError::RetireReclaimed { .. })
    ));
    assert_eq!(r.ids, vec![10]);
}
#[test]
fn recovery_mixed_referenced_and_unreferenced_counts_correctly() {
    let mut x = Cat {
        items: vec![c(1, 10), c(2, 20)],
        ..Default::default()
    };
    let q = res(vec![1]);
    let mut r = rec();
    assert_eq!(
        recover_outstanding_candidates(&mut x, &q, &mut r).unwrap(),
        CandidateRecoveryReport {
            referenced_retired: 1,
            unreferenced_reclaimed: 1
        }
    );
}
#[test]
fn retry_after_reclaim_then_retire_failure_is_safe_with_idempotent_reclaimer() {
    let mut x = cat();
    x.retire_err = true;
    let q = res(vec![]);
    let mut r = rec();
    assert!(recover_outstanding_candidates(&mut x, &q, &mut r).is_err());
    x.retire_err = false;
    recover_outstanding_candidates(&mut x, &q, &mut r).unwrap();
    assert_eq!(r.ids, vec![10, 10]);
}
#[test]
fn producer_receives_factor_without_replica_mapping() {
    struct P;
    impl VerifiedCandidateProducer<(), u32, u64> for P {
        type Error = ();
        fn prepare_verified_candidate(
            &mut self,
            _: (),
            f: NFactor,
        ) -> Result<VerifiedCandidate<u32, u64>, ()> {
            assert_eq!(f, NFactor::N2);
            Ok(c(1, 2))
        }
    }
    let mut p = P;
    p.prepare_verified_candidate((), NFactor::N2).unwrap();
}
