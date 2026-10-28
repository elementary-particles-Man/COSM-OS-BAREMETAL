#![cfg(not(target_os = "uefi"))]
extern crate alloc;
pub mod storage {
    pub mod genesis_identity {
        include!("../src/storage/genesis_identity.rs");
    }
    pub mod genesis {
        include!("../src/storage/genesis.rs");
    }
    pub mod data_id_allocator {
        include!("../src/storage/data_id_allocator.rs");
    }
    pub mod frontier_journal {
        include!("../src/storage/frontier_journal.rs");
    }
}
use storage::data_id_allocator::*;
use storage::frontier_journal::*;
use storage::genesis::*;
use storage::genesis_identity::*;
#[test]
fn genesis_roundtrip_and_three_replica_match() {
    let g = GenesisRecord::new(FsUuid([7; 16]));
    let b = g.encode();
    assert_eq!(
        GenesisRecord::require_equal(&[GenesisRecord::decode(&b).unwrap(); 3]),
        Ok(g)
    );
}
#[test]
fn genesis_mismatch_is_not_mountable() {
    let a = GenesisRecord::new(FsUuid([1; 16]));
    let b = GenesisRecord::new(FsUuid([2; 16]));
    assert_eq!(
        GenesisRecord::require_equal(&[a, a, b]),
        Err(GenesisError::Mismatch)
    );
}
#[test]
fn witness_older_or_unavailable_is_fail_closed() {
    struct B;
    impl FrontierPersistence for B {
        fn load_frontier(&mut self) -> Result<FrontierRecord, ()> {
            Ok(FrontierRecord {
                next: DataId(4),
                state: FrontierState::Confirmed,
                recovered_from_old_snapshot: false,
            })
        }
        fn persist_frontier(&mut self, _: DataId) -> Result<(), ()> {
            Ok(())
        }
    }
    struct W;
    impl TrustedHighWaterWitness for W {
        fn high_water(&mut self, _: FsUuid) -> Result<DataId, ()> {
            Ok(DataId(5))
        }
    }
    let mut x = WitnessedFrontier {
        backend: B,
        witness: W,
        fs_uuid: FsUuid([0; 16]),
    };
    assert_eq!(x.load_frontier().unwrap().state, FrontierState::Unknown);
}
