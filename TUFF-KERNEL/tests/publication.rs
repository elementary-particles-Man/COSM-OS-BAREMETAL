#![cfg(not(target_os = "uefi"))]
extern crate alloc;
pub mod storage {
    pub mod genesis_identity {
        include!("../src/storage/genesis_identity.rs");
    }
    pub mod commit_evidence {
        include!("../src/storage/commit_evidence.rs");
    }
    pub mod publication {
        include!("../src/storage/publication.rs");
    }
}
use storage::commit_evidence::*;
use storage::genesis_identity::*;
use storage::publication::*;
#[derive(Default)]
struct B {
    version: u64,
    changed: bool,
    steps: u8,
}
impl PublicationBackend for B {
    fn current(&mut self) -> Result<(u64, [u8; 32]), ()> {
        if self.changed {
            Ok((9, [1; 32]))
        } else {
            Ok((1, [0; 32]))
        }
    }
    fn persist_fmc(&mut self) -> Result<(), ()> {
        self.steps += 1;
        Ok(())
    }
    fn persist_tod(&mut self) -> Result<(), ()> {
        self.steps += 1;
        Ok(())
    }
    fn append_evidence(&mut self, _: CommitEvidence) -> Result<(), ()> {
        self.steps += 1;
        Ok(())
    }
    fn activate(&mut self) -> Result<(), ()> {
        self.steps += 1;
        Ok(())
    }
}
fn ev() -> CommitEvidence {
    CommitEvidence {
        fs_uuid: FsUuid([1; 16]),
        transaction_id: 1,
        data_id: DataId(2),
        generation: 1,
        previous_digest: [0; 32],
        fmc_lba: 1,
        fmc_digest: [2; 32],
        tod_lba: 2,
        tod_digest: [3; 32],
        frontier_high_water: 3,
    }
}
#[test]
fn evidence_roundtrip() {
    let e = ev();
    assert_eq!(CommitEvidence::decode(&e.encode()).unwrap(), e);
}
#[test]
fn publication_linearizes_only_after_evidence() {
    let mut p = PublicationEngine::new(B::default());
    assert_eq!(p.publish(ev(), (1, [0; 32])), Ok(()));
    assert_eq!(p.state(), PublicationState::Committed);
}
#[test]
fn conflict_does_not_activate() {
    let mut b = B::default();
    b.changed = true;
    let mut p = PublicationEngine::new(b);
    assert_eq!(
        p.publish(ev(), (1, [0; 32])),
        Err(PublicationError::Conflict)
    );
    assert_eq!(p.state(), PublicationState::Failed);
}
