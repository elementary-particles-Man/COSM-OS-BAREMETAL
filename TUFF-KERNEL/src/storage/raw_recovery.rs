use super::commit_evidence::CommitEvidence;
use super::genesis_identity::{DataId, FsUuid};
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
