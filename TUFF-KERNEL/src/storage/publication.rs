use super::commit_evidence::CommitEvidence;
use super::genesis_identity::{DataId, FsUuid};
use super::publication_lock::{LockError, PublicationLock};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicationState {
    Prepared,
    PhysicalVerified,
    TodVerified,
    Committed,
    Failed,
    OutcomeUnknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicationError {
    LockBusy,
    Conflict,
    PhysicalFailed,
    TodFailed,
    EvidenceFailed,
    AlreadyCompleted,
}
pub trait PublicationBackend {
    fn current(&mut self) -> Result<(u64, [u8; 32]), ()>;
    fn persist_fmc(&mut self) -> Result<(), ()>;
    fn persist_tod(&mut self) -> Result<(), ()>;
    fn append_evidence(&mut self, evidence: CommitEvidence) -> Result<(), ()>;
    fn activate(&mut self) -> Result<(), ()>;
}
pub struct PublicationEngine<B: PublicationBackend> {
    backend: B,
    state: PublicationState,
}
impl<B: PublicationBackend> PublicationEngine<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            state: PublicationState::Prepared,
        }
    }
    pub fn state(&self) -> PublicationState {
        self.state
    }

    /// Publishes one object while holding the existing FS/DataID lock.
    /// The lock is acquired before any candidate backend mutation and is
    /// released on every return path, including physical and evidence errors.
    pub fn publish_locked(
        &mut self,
        lock: &mut PublicationLock,
        fs_uuid: FsUuid,
        data_id: DataId,
        evidence: CommitEvidence,
        expected: (u64, [u8; 32]),
    ) -> Result<(), PublicationError> {
        lock.acquire(fs_uuid, data_id)
            .map_err(|error| match error {
                LockError::WriterBusy | LockError::DataBusy | LockError::WrongOwner => {
                    PublicationError::LockBusy
                }
            })?;
        let result = self.publish(evidence, expected);
        lock.release();
        result
    }
    pub fn publish(
        &mut self,
        evidence: CommitEvidence,
        expected: (u64, [u8; 32]),
    ) -> Result<(), PublicationError> {
        if self.state != PublicationState::Prepared {
            return Err(PublicationError::AlreadyCompleted);
        };
        if self
            .backend
            .current()
            .map_err(|_| PublicationError::Conflict)?
            != expected
        {
            self.state = PublicationState::Failed;
            return Err(PublicationError::Conflict);
        };
        self.backend.persist_fmc().map_err(|_| {
            self.state = PublicationState::Failed;
            PublicationError::PhysicalFailed
        })?;
        self.state = PublicationState::PhysicalVerified;
        self.backend.persist_tod().map_err(|_| {
            self.state = PublicationState::Failed;
            PublicationError::TodFailed
        })?;
        self.state = PublicationState::TodVerified;
        if self
            .backend
            .current()
            .map_err(|_| PublicationError::Conflict)?
            != expected
        {
            self.state = PublicationState::Failed;
            return Err(PublicationError::Conflict);
        };
        self.backend.append_evidence(evidence).map_err(|_| {
            self.state = PublicationState::OutcomeUnknown;
            PublicationError::EvidenceFailed
        })?;
        self.backend.activate().map_err(|_| {
            self.state = PublicationState::OutcomeUnknown;
            PublicationError::EvidenceFailed
        })?;
        self.state = PublicationState::Committed;
        Ok(())
    }
}
