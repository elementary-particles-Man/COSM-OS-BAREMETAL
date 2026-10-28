use super::block_device::BlockDevice;
use super::commit_evidence::CommitEvidence;
use super::metadata_store::{ThreeReplicaMetadataStore, METADATA_RECORD_BYTES, SECTORS_PER_RECORD};
use super::replica_3n::{Replica3nError, Replica3nReadError};

pub const EVIDENCE_LBA: u64 = 2048;

pub struct PhysicalEvidenceStore<D0, D1, D2> {
    pub store: ThreeReplicaMetadataStore<D0, D1, D2>,
    pub next_record: u64,
}

impl<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice> PhysicalEvidenceStore<D0, D1, D2> {
    pub fn append(&mut self, evidence: &CommitEvidence) -> Result<u64, EvidenceStoreError> {
        let lba = EVIDENCE_LBA
            .checked_add(
                self.next_record
                    .checked_mul(SECTORS_PER_RECORD)
                    .ok_or(EvidenceStoreError::Overflow)?,
            )
            .ok_or(EvidenceStoreError::Overflow)?;
        let bytes = evidence.encode();
        self.store
            .write_record(lba, &bytes)
            .map_err(EvidenceStoreError::Write)?;
        self.next_record = self
            .next_record
            .checked_add(1)
            .ok_or(EvidenceStoreError::Overflow)?;
        Ok(lba)
    }

    pub fn read(&mut self, index: u64) -> Result<CommitEvidence, EvidenceStoreError> {
        let lba = EVIDENCE_LBA
            .checked_add(
                index
                    .checked_mul(SECTORS_PER_RECORD)
                    .ok_or(EvidenceStoreError::Overflow)?,
            )
            .ok_or(EvidenceStoreError::Overflow)?;
        let mut bytes = [0u8; METADATA_RECORD_BYTES];
        self.store
            .read_record(lba, &mut bytes)
            .map_err(EvidenceStoreError::Read)?;
        CommitEvidence::decode(&bytes).map_err(|_| EvidenceStoreError::Invalid)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceStoreError {
    Overflow,
    Invalid,
    Write(Replica3nError),
    Read(Replica3nReadError),
}
