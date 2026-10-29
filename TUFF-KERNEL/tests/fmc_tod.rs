#![cfg(not(target_os = "uefi"))]
extern crate alloc;
pub mod storage {
    pub mod genesis_identity {
        include!("../src/storage/genesis_identity.rs");
    }
    pub mod fmc_format {
        include!("../src/storage/fmc_format.rs");
    }
    pub mod tod {
        include!("../src/storage/tod.rs");
    }
}
use storage::fmc_format::*;
use storage::genesis_identity::*;
use storage::tod::*;
#[test]
fn fmc_roundtrip_and_pending_limit() {
    let x = FmcControlSnapshot {
        identity: ObjectIdentity::new(FsUuid([1; 16]), DataId(2)),
        generation: 3,
        secid: 4,
        j_generation: 5,
        last_marker: 6,
        pending_count: 5,
        committed_ref: Some(DataId(1)),
        pending_refs: [
            Some(DataId(2)),
            Some(DataId(3)),
            Some(DataId(4)),
            None,
            None,
        ],
    };
    assert_eq!(FmcControlSnapshot::decode(&x.encode().unwrap()).unwrap(), x);
    let mut y = x;
    y.pending_count = 6;
    assert_eq!(y.encode(), Err(FmcError::TooManyPending));
}
#[test]
fn tod_rejects_duplicate_and_keeps_current() {
    let mut t = TodDirectory::new();
    let id = DataId(9);
    let l = FmcLocator {
        lba: 10,
        generation: 1,
    };
    assert_eq!(t.publish(id, l), Ok(()));
    assert_eq!(t.publish(id, l), Err(TodError::Duplicate));
    assert_eq!(t.current(id), Ok(l));
}
