use super::commit_evidence::CommitEvidence;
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
