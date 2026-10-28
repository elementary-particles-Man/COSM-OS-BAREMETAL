#![cfg(not(target_os = "uefi"))]
extern crate alloc;
pub mod storage {
    pub mod genesis_identity {
        include!("../src/storage/genesis_identity.rs");
    }
    pub mod commit_evidence {
        include!("../src/storage/commit_evidence.rs");
    }
    pub mod tod {
        include!("../src/storage/tod.rs");
    }
    pub mod raw_recovery {
        include!("../src/storage/raw_recovery.rs");
    }
    pub mod n_control {
        include!("../src/storage/n_control.rs");
    }
}
use storage::commit_evidence::*;
use storage::genesis_identity::*;
use storage::n_control::*;
use storage::raw_recovery::*;
fn e(g: u64) -> CommitEvidence {
    CommitEvidence {
        fs_uuid: FsUuid([1; 16]),
        transaction_id: g,
        data_id: DataId(2),
        generation: g,
        previous_digest: [0; 32],
        fmc_lba: g,
        fmc_digest: [2; 32],
        tod_lba: g,
        tod_digest: [3; 32],
        frontier_high_water: g,
    }
}
#[test]
fn recovery_selects_newest_generation() {
    assert_eq!(
        select_current(FsUuid([1; 16]), &[e(1), e(2)])
            .unwrap()
            .generation,
        2
    );
}
#[test]
fn n_pending_five_then_cr_and_human_transitions() {
    let mut n = NState::new();
    for i in 0..5 {
        assert_eq!(n.add_pending(DataId(i + 1)), Ok(i + 1));
    }
    assert_eq!(n.add_pending(DataId(6)), Err(NError::CrRequired));
    assert_eq!(n.commit(), Ok(()));
    assert_eq!(n.committed, Some(DataId(5)));
    assert_eq!(n.add_pending(DataId(9)), Ok(1));
    assert_eq!(n.reject(), Ok(()));
    assert_eq!(n.committed, Some(DataId(5)));
}
