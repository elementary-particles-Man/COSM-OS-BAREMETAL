use super::commit_evidence::CommitEvidence;
use super::genesis_identity::FsUuid;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryError {
    Conflict,
    Incomplete,
    WrongFs,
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
