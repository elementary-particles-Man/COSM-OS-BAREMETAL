#![cfg(not(target_os = "uefi"))]
extern crate alloc;
pub mod storage {
    pub mod genesis_identity {
        include!("../src/storage/genesis_identity.rs");
    }
    pub mod data_id_allocator {
        include!("../src/storage/data_id_allocator.rs");
    }
}
use storage::data_id_allocator::*;
use storage::genesis_identity::*;
#[derive(Default)]
struct Backend {
    record: Option<FrontierRecord>,
    persisted: Vec<DataId>,
    fail: bool,
}
impl FrontierPersistence for Backend {
    fn load_frontier(&mut self) -> Result<FrontierRecord, ()> {
        self.record.ok_or(())
    }
    fn persist_frontier(&mut self, next: DataId) -> Result<(), ()> {
        if self.fail {
            return Err(());
        }
        self.persisted.push(next);
        self.record = Some(FrontierRecord {
            next,
            state: FrontierState::Confirmed,
            recovered_from_old_snapshot: false,
        });
        Ok(())
    }
}
fn confirmed(next: u64) -> Backend {
    Backend {
        record: Some(FrontierRecord {
            next: DataId(next),
            state: FrontierState::Confirmed,
            recovered_from_old_snapshot: false,
        }),
        ..Default::default()
    }
}
#[test]
fn identity_includes_fs_uuid() {
    let id = DataId(7);
    assert_eq!(
        ObjectIdentity::new(FsUuid([1; 16]), id),
        ObjectIdentity::new(FsUuid([1; 16]), id)
    );
    assert_ne!(
        ObjectIdentity::new(FsUuid([1; 16]), id),
        ObjectIdentity::new(FsUuid([2; 16]), id)
    );
}
#[test]
fn persistence_precedes_publication_and_never_reuses() {
    let mut a = DataIdAllocator::load(confirmed(10));
    assert_eq!(a.allocate(), Ok(DataId(10)));
    assert_eq!(a.allocate(), Ok(DataId(11)));
}
#[test]
fn persistence_failure_publishes_nothing() {
    let mut b = confirmed(4);
    b.fail = true;
    let mut a = DataIdAllocator::load(b);
    assert_eq!(a.allocate(), Err(AllocationError::PersistenceFailed));
}
#[test]
fn unknown_old_snapshot_and_overflow_fail_closed() {
    let old = Backend {
        record: Some(FrontierRecord {
            next: DataId(8),
            state: FrontierState::Confirmed,
            recovered_from_old_snapshot: true,
        }),
        ..Default::default()
    };
    assert_eq!(
        DataIdAllocator::load(old).allocate(),
        Err(AllocationError::FrontierUnknown)
    );
    let mut a = DataIdAllocator::load(confirmed(u64::MAX));
    assert_eq!(a.allocate(), Err(AllocationError::Overflow));
}
