#![cfg(not(target_os = "uefi"))]

extern crate alloc;

pub mod storage {
    pub mod genesis_identity {
        include!("../src/storage/genesis_identity.rs");
    }
    pub mod n_control {
        include!("../src/storage/n_control.rs");
    }
    pub mod human_operation {
        include!("../src/storage/human_operation.rs");
    }
}

use storage::genesis_identity::DataId;
use storage::human_operation::{HumanAuthority, HumanController, HumanOperationError};
use storage::n_control::{NError, NState};

struct Authority(bool);
impl HumanAuthority for Authority {
    fn authorize(&self, _: u8, _: DataId) -> bool {
        self.0
    }
}

#[test]
fn pending_five_then_cr_required() {
    let mut state = NState::new();
    for id in 1..=5 {
        assert_eq!(state.add_pending(DataId(id)), Ok(id as u8));
    }
    assert_eq!(state.pending_count(), 5);
    assert_eq!(state.add_pending(DataId(6)), Err(NError::CrRequired));
    assert_eq!(state.pending_count(), 5);
}

#[test]
fn unauthorized_human_operations_do_not_mutate() {
    let mut state = NState::new();
    state.add_pending(DataId(7)).unwrap();
    let before = state;
    let controller = HumanController {
        authority: Authority(false),
    };
    assert_eq!(
        controller.commit(&mut state, DataId(7)),
        Err(HumanOperationError::NotAuthorized)
    );
    assert_eq!(
        controller.reject(&mut state, DataId(7)),
        Err(HumanOperationError::NotAuthorized)
    );
    assert_eq!(state, before);
}

#[test]
fn human_commit_and_reject_update_only_after_publication() {
    let controller = HumanController {
        authority: Authority(true),
    };
    let mut committed = NState::new();
    committed.add_pending(DataId(8)).unwrap();
    assert!(controller
        .commit_published(&mut committed, DataId(8), |_| Ok(()))
        .is_ok());
    assert_eq!(committed.committed(), Some(DataId(8)));
    assert_eq!(committed.pending_count(), 0);

    let mut rejected = NState::new();
    rejected.committed = Some(DataId(1));
    rejected.add_pending(DataId(9)).unwrap();
    assert!(controller
        .reject_published(&mut rejected, DataId(9), |_| Ok(()))
        .is_ok());
    assert_eq!(rejected.committed(), Some(DataId(1)));
    assert_eq!(rejected.pending_count(), 0);

    let mut failed = NState::new();
    failed.add_pending(DataId(10)).unwrap();
    assert_eq!(
        controller.commit_published(&mut failed, DataId(10), |_| Err(())),
        Err(HumanOperationError::PublicationFailed)
    );
    assert_eq!(failed.pending_count(), 1);
}
