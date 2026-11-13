use super::commit_evidence::CommitEvidence;
use super::fmc_format::FmcControlSnapshot;
use super::genesis_identity::FsUuid;
use super::replica_3n::Replica3nLocation;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryError {
    Conflict,
    Incomplete,
    WrongFs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommittedCurrent {
    pub fmc_lba: u64,
    pub fmc: FmcControlSnapshot,
    pub evidence: CommitEvidence,
}

/// Selects one committed candidate per independent physical replica and only
/// returns a candidate observed on all three distinct replicas.
pub fn select_committed_current_3n(
    fs: FsUuid,
    data_id: super::genesis_identity::DataId,
    replicas: [(Replica3nLocation, &[CommitEvidence]); 3],
    fmc_candidates: &[(u64, FmcControlSnapshot)],
) -> Result<CommittedCurrent, RecoveryError> {
    if replicas[0].0 == replicas[1].0
        || replicas[0].0 == replicas[2].0
        || replicas[1].0 == replicas[2].0
    {
        return Err(RecoveryError::Conflict);
    }

    let mut candidates = alloc::vec::Vec::new();
    for (_, records) in replicas {
        for record in records {
            if record.fs_uuid != fs {
                return Err(RecoveryError::WrongFs);
            }
            if record.data_id != data_id {
                continue;
            }
            if !candidates
                .iter()
                .any(|candidate: &CommitEvidence| candidate.digest() == record.digest())
            {
                candidates.push(*record);
            }
        }
    }
    let mut selected: Option<CommitEvidence> = None;
    for candidate in candidates {
        let votes = replicas
            .iter()
            .filter(|(_, records)| {
                records.iter().any(|record| {
                    record.data_id == data_id && record.digest() == candidate.digest()
                })
            })
            .count();
        if votes != 3 {
            continue;
        }
        if let Some(current) = selected {
            if current.generation == candidate.generation && current.digest() != candidate.digest()
            {
                return Err(RecoveryError::Conflict);
            }
            if candidate.generation > current.generation {
                selected = Some(candidate);
            }
        } else {
            selected = Some(candidate);
        }
    }
    let selected = selected.ok_or(RecoveryError::Incomplete)?;
    if selected.fs_uuid != fs || selected.data_id != data_id {
        return Err(RecoveryError::WrongFs);
    }
    select_committed_current(fs, data_id, &[selected], fmc_candidates)
}

/// Resolves an already verified committed Evidence set to its matching FMC.
///
/// This is deliberately read-only: it does not repair TOD, publish metadata,
/// or promote an uncommitted FMC. The caller must provide only Evidence that
/// has already passed the physical replica verification for the operation.
pub fn select_committed_current(
    fs: FsUuid,
    data_id: super::genesis_identity::DataId,
    evidence: &[CommitEvidence],
    fmc_candidates: &[(u64, FmcControlSnapshot)],
) -> Result<CommittedCurrent, RecoveryError> {
    let matching: alloc::vec::Vec<CommitEvidence> = evidence
        .iter()
        .copied()
        .filter(|record| record.data_id == data_id)
        .collect();
    let selected = select_current(fs, &matching)?;

    for (fmc_lba, fmc) in fmc_candidates {
        if fmc.identity.fs_uuid != fs
            || fmc.identity.data_id != data_id
            || fmc.generation != selected.generation
        {
            continue;
        }
        let encoded = match fmc.encode() {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        if selected.fmc_lba == *fmc_lba && selected.fmc_digest == sha256(&encoded) {
            return Ok(CommittedCurrent {
                fmc_lba: *fmc_lba,
                fmc: *fmc,
                evidence: selected,
            });
        }
    }
    Err(RecoveryError::Incomplete)
}

fn sha256(bytes: &[u8; super::fmc_format::FMC_BYTES]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}
pub fn select_current(
    fs: FsUuid,
    records: &[CommitEvidence],
) -> Result<CommitEvidence, RecoveryError> {
    let mut selected: Option<CommitEvidence> = None;
    for r in records {
        if r.fs_uuid != fs {
            return Err(RecoveryError::WrongFs);
        };
        if let Some(x) = selected {
            if r.data_id == x.data_id && r.generation == x.generation && r.digest() != x.digest() {
                return Err(RecoveryError::Conflict);
            };
            if r.data_id == x.data_id && r.generation > x.generation {
                selected = Some(*r);
            }
        } else {
            selected = Some(*r)
        }
    }
    selected.ok_or(RecoveryError::Incomplete)
}

pub fn select_currents(
    fs: FsUuid,
    records: &[CommitEvidence],
) -> Result<alloc::vec::Vec<CommitEvidence>, RecoveryError> {
    let mut selected = alloc::vec::Vec::new();
    for record in records {
        if record.fs_uuid != fs {
            return Err(RecoveryError::WrongFs);
        }
        if let Some(index) = selected
            .iter()
            .position(|x: &CommitEvidence| x.data_id == record.data_id)
        {
            let current = selected[index];
            if current.generation == record.generation && current.digest() != record.digest() {
                return Err(RecoveryError::Conflict);
            }
            if record.generation > current.generation {
                selected[index] = *record;
            }
        } else {
            selected.push(*record);
        }
    }
    if selected.is_empty() {
        return Err(RecoveryError::Incomplete);
    }
    selected.sort_by_key(|record| record.data_id.0);
    Ok(selected)
}

/// Compares independently verified 3N commit groups without selecting either
/// branch.  This is used by the dual-branch recovery integration path.
pub fn detect_dual_commit_conflict(
    fs: FsUuid,
    data_id: super::genesis_identity::DataId,
    groups: [&[CommitEvidence]; 2],
) -> Result<(), RecoveryError> {
    let mut identities = alloc::vec::Vec::new();
    for group in groups {
        if group.len() != 3 {
            return Err(RecoveryError::Incomplete);
        }
        let first = group[0];
        if first.fs_uuid != fs || first.data_id != data_id {
            return Err(RecoveryError::WrongFs);
        }
        if group.iter().any(|record| {
            record.fs_uuid != fs
                || record.data_id != data_id
                || record.generation != first.generation
                || record.digest() != first.digest()
        }) {
            return Err(RecoveryError::Incomplete);
        }
        identities.push(first.digest());
    }
    if identities[0] != identities[1] {
        Err(RecoveryError::Conflict)
    } else {
        Err(RecoveryError::Incomplete)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::genesis_identity::{DataId, ObjectIdentity};

    fn fixture(
        generation: u64,
        transaction_id: u64,
    ) -> (FsUuid, DataId, FmcControlSnapshot, CommitEvidence) {
        let fs = FsUuid([0x11; 16]);
        let data_id = DataId(7);
        let fmc = FmcControlSnapshot {
            identity: ObjectIdentity::new(fs, data_id),
            generation,
            secid: 42,
            j_generation: 2,
            last_marker: 9,
            pending_count: 0,
            committed_ref: Some(data_id),
            pending_refs: [None; 5],
        };
        let fmc_digest = sha256(&fmc.encode().unwrap());
        let evidence = CommitEvidence {
            fs_uuid: fs,
            transaction_id,
            data_id,
            generation,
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
    fn one_and_two_replica_new_candidates_keep_old_three_replica_current() {
        let (fs, data_id, old_fmc, old) = fixture(2, 2);
        let (_, _, new_fmc, new) = fixture(3, 3);
        let one_new = [
            (Replica3nLocation::new(0, 1), &[new, old][..]),
            (Replica3nLocation::new(0, 2), &[old][..]),
            (Replica3nLocation::new(0, 3), &[old][..]),
        ];
        let current = select_committed_current_3n(
            fs,
            data_id,
            one_new,
            &[(16408, old_fmc), (16408, new_fmc)],
        )
        .unwrap();
        assert_eq!(current.evidence.generation, 2);

        let two_new = [
            (Replica3nLocation::new(0, 1), &[new, old][..]),
            (Replica3nLocation::new(0, 2), &[new, old][..]),
            (Replica3nLocation::new(0, 3), &[old][..]),
        ];
        let current = select_committed_current_3n(
            fs,
            data_id,
            two_new,
            &[(16408, old_fmc), (16408, new_fmc)],
        )
        .unwrap();
        assert_eq!(current.evidence.generation, 2);
    }

    #[test]
    fn three_matching_replica_candidates_select_new_current() {
        let (fs, data_id, old_fmc, old) = fixture(2, 2);
        let (_, _, new_fmc, new) = fixture(3, 3);
        let replicas = [
            (Replica3nLocation::new(0, 1), &[new, old][..]),
            (Replica3nLocation::new(0, 2), &[new, old][..]),
            (Replica3nLocation::new(0, 3), &[new, old][..]),
        ];
        let current = select_committed_current_3n(
            fs,
            data_id,
            replicas,
            &[(16408, old_fmc), (16408, new_fmc)],
        )
        .unwrap();
        assert_eq!(current.evidence.generation, 3);
    }
}
