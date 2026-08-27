#![cfg(not(target_os = "uefi"))]
extern crate alloc;
#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}
pub mod security {
    pub mod s {
        include!("../src/security/s.rs");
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
}
#[path = "../src/storage/logical_io.rs"]
pub mod logical_io;

use alloc::vec::Vec;
use storage::n_state::NFactor;
use storage::verified_candidate::{
    CandidateReclaimer, CandidateRecoveryCatalog, CandidateReferenceResolver, VerifiedCandidate,
    VerifiedCandidateProducer,
};

struct Producer;
impl VerifiedCandidateProducer<Vec<u8>, u32, u64> for Producer {
    type Error = ();
    fn prepare_verified_candidate(
        &mut self,
        _: Vec<u8>,
        _: NFactor,
    ) -> Result<VerifiedCandidate<u32, u64>, ()> {
        Ok(VerifiedCandidate::from_verified_parts(200, 900))
    }
}
struct Catalog {
    entries: Vec<VerifiedCandidate<u32, u64>>,
    retired: Vec<u64>,
}
impl CandidateRecoveryCatalog<u32, u64> for Catalog {
    type Error = ();
    fn load_outstanding(&self) -> Result<Vec<VerifiedCandidate<u32, u64>>, ()> {
        Ok(self
            .entries
            .iter()
            .map(|c| VerifiedCandidate::from_verified_parts(*c.set_id(), *c.recovery_id()))
            .collect())
    }
    fn retire(&mut self, id: &u64) -> Result<(), ()> {
        self.retired.push(*id);
        Ok(())
    }
}
struct Resolver(bool);
impl CandidateReferenceResolver<u32> for Resolver {
    type Error = ();
    fn is_referenced(&self, _: &u32) -> Result<bool, ()> {
        Ok(self.0)
    }
}
struct Reclaimer {
    calls: Vec<u64>,
}
impl CandidateReclaimer<u32, u64> for Reclaimer {
    type Error = ();
    fn reclaim_unreferenced(&mut self, c: &VerifiedCandidate<u32, u64>) -> Result<(), ()> {
        self.calls.push(*c.recovery_id());
        Ok(())
    }
}

#[test]
fn candidate_accessors_preserve_identity() {
    let c = VerifiedCandidate::from_verified_parts(7, 9);
    assert_eq!((*c.set_id(), *c.recovery_id()), (7, 9));
}
#[test]
fn producer_receives_factor_without_replica_conversion() {
    let mut p = Producer;
    assert_eq!(
        *p.prepare_verified_candidate(Vec::new(), NFactor::N2)
            .unwrap()
            .set_id(),
        200
    );
}
#[test]
fn referenced_candidate_is_retired_without_reclaim() {
    let mut cat = Catalog {
        entries: vec![VerifiedCandidate::from_verified_parts(1, 10)],
        retired: Vec::new(),
    };
    let mut rec = Reclaimer { calls: Vec::new() };
    let report = storage::verified_candidate::recover_outstanding_candidates(
        &mut cat,
        &Resolver(true),
        &mut rec,
    )
    .unwrap();
    assert_eq!(report.referenced_retired, 1);
    assert!(rec.calls.is_empty());
}
#[test]
fn unreferenced_candidate_is_reclaimed_then_retired() {
    let mut cat = Catalog {
        entries: vec![VerifiedCandidate::from_verified_parts(1, 10)],
        retired: Vec::new(),
    };
    let mut rec = Reclaimer { calls: Vec::new() };
    let report = storage::verified_candidate::recover_outstanding_candidates(
        &mut cat,
        &Resolver(false),
        &mut rec,
    )
    .unwrap();
    assert_eq!(report.unreferenced_reclaimed, 1);
    assert_eq!(rec.calls, vec![10]);
    assert_eq!(cat.retired, vec![10]);
}
