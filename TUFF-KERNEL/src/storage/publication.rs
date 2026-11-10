use super::block_device::BlockDevice;
use super::commit_evidence::CommitEvidence;
use super::fmc_format::FmcControlSnapshot;
use super::genesis_identity::{DataId, FsUuid};
use super::metadata_store::ThreeReplicaMetadataStore;
use super::publication_lock::{LockError, PublicationLock};
use super::tod::TodDirectory;
use sha2::{Digest, Sha256};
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
    ReadOnly,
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

pub struct PhysicalPublicationBackend<D0, D1, D2> {
    pub store: ThreeReplicaMetadataStore<D0, D1, D2>,
    pub fmc_lba: u64,
    pub tod_lba: u64,
    pub current: (u64, [u8; 32]),
    pub candidate_fmc: [u8; 4096],
    pub candidate_tod: [u8; 4096],
    pub evidence_index: u64,
    pub replica_hook: Option<fn(u8)>,
    pub tod_replica_hook: Option<fn(u8)>,
    pub evidence_replica_hook: Option<fn(u8)>,
    pub stage_hook: Option<fn(u8)>,
}

impl<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice> PhysicalPublicationBackend<D0, D1, D2> {
    pub fn prepare(
        store: ThreeReplicaMetadataStore<D0, D1, D2>,
        fmc_lba: u64,
        tod_lba: u64,
        fmc: &FmcControlSnapshot,
        tod: &TodDirectory,
    ) -> Result<Self, PublicationError> {
        let candidate_fmc = fmc.encode().map_err(|_| PublicationError::PhysicalFailed)?;
        let candidate_tod = tod.encode_page().map_err(|_| PublicationError::TodFailed)?;
        Ok(Self {
            store,
            fmc_lba,
            tod_lba,
            current: (0, [0; 32]),
            candidate_fmc,
            candidate_tod,
            // Keep the bootstrap generation-1 evidence in slot 0.  Generation
            // 10+ publications use subsequent slots so an interrupted append
            // cannot destroy the last fully committed evidence.
            evidence_index: fmc.generation.saturating_sub(9),
            replica_hook: None,
            tod_replica_hook: None,
            evidence_replica_hook: None,
            stage_hook: None,
        })
    }

    pub fn set_replica_hook(&mut self, hook: Option<fn(u8)>) {
        self.replica_hook = hook;
        self.store.set_replica_hook(hook);
    }

    pub fn set_stage_hook(&mut self, hook: Option<fn(u8)>) {
        self.stage_hook = hook;
    }

    pub fn set_tod_replica_hook(&mut self, hook: Option<fn(u8)>) {
        self.tod_replica_hook = hook;
    }

    pub fn set_evidence_replica_hook(&mut self, hook: Option<fn(u8)>) {
        self.evidence_replica_hook = hook;
    }
}

impl<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice> PublicationBackend
    for PhysicalPublicationBackend<D0, D1, D2>
{
    fn current(&mut self) -> Result<(u64, [u8; 32]), ()> {
        Ok(self.current)
    }
    fn persist_fmc(&mut self) -> Result<(), ()> {
        if let Some(hook) = self.stage_hook {
            hook(0);
        }
        self.store
            .write_record(self.fmc_lba, &self.candidate_fmc)
            .map_err(|_| ())
    }
    fn persist_tod(&mut self) -> Result<(), ()> {
        if let Some(hook) = self.stage_hook {
            hook(1);
        }
        self.store.set_replica_hook(self.tod_replica_hook);
        let result = self
            .store
            .write_record(self.tod_lba, &self.candidate_tod)
            .map_err(|_| ());
        self.store.set_replica_hook(self.replica_hook);
        result
    }
    fn append_evidence(&mut self, evidence: CommitEvidence) -> Result<(), ()> {
        if let Some(hook) = self.stage_hook {
            hook(2);
        }
        let bytes = evidence.encode();
        self.store.set_replica_hook(self.evidence_replica_hook);
        let result = self
            .store
            .write_record(2048 + self.evidence_index * 8, &bytes)
            .map_err(|_| ());
        self.store.set_replica_hook(self.replica_hook);
        result?;
        self.evidence_index = self.evidence_index.checked_add(1).ok_or(())?;
        Ok(())
    }
    fn activate(&mut self) -> Result<(), ()> {
        self.current = (
            self.current.0.checked_add(1).ok_or(())?,
            Sha256::digest(self.candidate_fmc).into(),
        );
        Ok(())
    }
}
pub struct PublicationEngine<B: PublicationBackend> {
    backend: B,
    state: PublicationState,
    read_only: bool,
}
impl<B: PublicationBackend> PublicationEngine<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            state: PublicationState::Prepared,
            read_only: false,
        }
    }
    pub fn state(&self) -> PublicationState {
        self.state
    }

    pub fn into_backend(self) -> B {
        self.backend
    }

    pub fn enter_read_only(&mut self) {
        self.read_only = true;
        self.state = PublicationState::Failed;
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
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
        if self.read_only {
            return Err(PublicationError::ReadOnly);
        }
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
