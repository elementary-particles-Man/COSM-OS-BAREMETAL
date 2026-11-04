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

    let candidates = replicas.map(|(_, records)| {
        let matching: alloc::vec::Vec<CommitEvidence> = records
            .iter()
            .copied()
            .filter(|record| record.data_id == data_id)
            .collect();
        select_current(fs, &matching)
    });
    let [first, second, third] = candidates;
    let first = first?;
    let second = second?;
    let third = third?;
    if first.digest() != second.digest() || first.digest() != third.digest() {
        return Err(RecoveryError::Conflict);
    }
    select_committed_current(fs, data_id, &[first], fmc_candidates)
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
