use tuff_kernel::storage::commit_evidence::CommitEvidence;
use tuff_kernel::storage::fmc_format::FmcControlSnapshot;
use tuff_kernel::storage::genesis_identity::{DataId, FsUuid, ObjectIdentity};
use tuff_kernel::storage::raw_recovery::{
    select_committed_current, select_committed_current_3n, RecoveryError,
};
use tuff_kernel::storage::replica_3n::Replica3nLocation;

fn fixture() -> (FsUuid, DataId, FmcControlSnapshot, CommitEvidence) {
    let fs = FsUuid([0x11; 16]);
    let data_id = DataId(7);
    let fmc = FmcControlSnapshot {
        identity: ObjectIdentity::new(fs, data_id),
        generation: 3,
        secid: 42,
        j_generation: 2,
        last_marker: 9,
        pending_count: 0,
        committed_ref: Some(data_id),
        pending_refs: [None; 5],
    };
    let fmc_digest = {
        use sha2::{Digest, Sha256};
        Sha256::digest(fmc.encode().unwrap()).into()
    };
    let evidence = CommitEvidence {
        fs_uuid: fs,
        transaction_id: 8,
        data_id,
        generation: 3,
        previous_digest: [0; 32],
        fmc_lba: 16408,
        fmc_digest,
        tod_lba: 2051,
        tod_digest: [1; 32],
        frontier_high_water: 8,
    };
    (fs, data_id, fmc, evidence)
}

#[test]
fn committed_current_reads_object_secid_from_verified_fmc() {
    let (fs, data_id, fmc, evidence) = fixture();
    let current = select_committed_current(fs, data_id, &[evidence], &[(16408, fmc)]).unwrap();
    assert_eq!(current.fmc.secid, 42);
    assert_eq!(current.evidence.generation, 3);
}

#[test]
fn committed_current_rejects_identity_and_generation_mismatch() {
    let (fs, data_id, fmc, evidence) = fixture();
    assert_eq!(
        select_committed_current(fs, DataId(8), &[evidence], &[(16408, fmc)]),
        Err(RecoveryError::Incomplete)
    );

    let other_fs = FsUuid([0x22; 16]);
    assert_eq!(
        select_committed_current(other_fs, data_id, &[evidence], &[(16408, fmc)]),
        Err(RecoveryError::WrongFs)
    );

    let mut wrong_generation = fmc;
    wrong_generation.generation = 4;
    assert_eq!(
        select_committed_current(fs, data_id, &[evidence], &[(16408, wrong_generation)]),
        Err(RecoveryError::Incomplete)
    );
}

#[test]
fn committed_current_rejects_orphan_fmc_and_digest_mismatch() {
    let (fs, data_id, fmc, evidence) = fixture();
    let mut orphan = fmc;
    orphan.generation = 4;
    assert_eq!(
        select_committed_current(fs, data_id, &[evidence], &[(16408, orphan)]),
        Err(RecoveryError::Incomplete)
    );

    let mut wrong_digest = evidence;
    wrong_digest.fmc_digest[0] ^= 1;
    assert_eq!(
        select_committed_current(fs, data_id, &[wrong_digest], &[(16408, fmc)]),
        Err(RecoveryError::Incomplete)
    );
}

#[test]
fn committed_current_3n_requires_one_matching_vote_per_physical_replica() {
    let (fs, data_id, fmc, evidence) = fixture();
    let replicas = [
        (Replica3nLocation::new(0, 1), &[evidence][..]),
        (Replica3nLocation::new(0, 2), &[evidence][..]),
        (Replica3nLocation::new(0, 3), &[evidence][..]),
    ];
    let current = select_committed_current_3n(fs, data_id, replicas, &[(16408, fmc)]).unwrap();
    assert_eq!(current.fmc_lba, 16408);
}

#[test]
fn committed_current_3n_rejects_partial_and_conflicting_votes() {
    let (fs, data_id, fmc, evidence) = fixture();
    let mut other = evidence;
    other.transaction_id += 1;
    let partial = [
        (Replica3nLocation::new(0, 1), &[evidence][..]),
        (Replica3nLocation::new(0, 2), &[evidence][..]),
        (Replica3nLocation::new(0, 3), &[][..]),
    ];
    assert_eq!(
        select_committed_current_3n(fs, data_id, partial, &[(16408, fmc)]),
        Err(RecoveryError::Incomplete)
    );
    let conflict = [
        (Replica3nLocation::new(0, 1), &[evidence][..]),
        (Replica3nLocation::new(0, 2), &[other][..]),
        (Replica3nLocation::new(0, 3), &[evidence][..]),
    ];
    assert_eq!(
        select_committed_current_3n(fs, data_id, conflict, &[(16408, fmc)]),
        Err(RecoveryError::Conflict)
    );
}
