#[cfg(not(test))]
use super::block_device::BlockDevice;
use super::data_id_allocator::{FrontierPersistence, FrontierRecord, FrontierState};
use super::genesis_identity::{DataId, FsUuid};
#[cfg(not(test))]
use super::metadata_store::{ThreeReplicaMetadataStore, METADATA_RECORD_BYTES, SECTORS_PER_RECORD};
#[cfg(not(test))]
use super::replica_3n::Replica3nError;
#[cfg(not(test))]
use sha2::{Digest, Sha256};

pub const FRONTIER_LBA: u64 = 24;

#[cfg(not(test))]
impl FrontierJournalRecord {
    pub fn encode(&self) -> [u8; METADATA_RECORD_BYTES] {
        let mut out = [0u8; METADATA_RECORD_BYTES];
        out[..8].copy_from_slice(b"TUFFFNT1");
        out[8..24].copy_from_slice(&self.fs_uuid.0);
        out[24..32].copy_from_slice(&self.sequence.to_le_bytes());
        out[32..40].copy_from_slice(&self.next.0.to_le_bytes());
        out[40..72].copy_from_slice(&self.previous_digest);
        out[72..104].copy_from_slice(&self.record_digest);
        out
    }

    pub fn decode(bytes: &[u8; METADATA_RECORD_BYTES]) -> Result<Self, ()> {
        if &bytes[..8] != b"TUFFFNT1" {
            return Err(());
        }
        let mut record = Self {
            fs_uuid: FsUuid(bytes[8..24].try_into().map_err(|_| ())?),
            sequence: u64::from_le_bytes(bytes[24..32].try_into().map_err(|_| ())?),
            next: DataId(u64::from_le_bytes(
                bytes[32..40].try_into().map_err(|_| ())?,
            )),
            previous_digest: bytes[40..72].try_into().map_err(|_| ())?,
            record_digest: bytes[72..104].try_into().map_err(|_| ())?,
        };
        let stored = record.record_digest;
        record.record_digest = [0; 32];
        let digest = Sha256::digest(record.encode());
        if stored != digest.as_slice() {
            return Err(());
        }
        record.record_digest = stored;
        Ok(record)
    }
}

#[cfg(not(test))]
pub struct PhysicalFrontierBackend<D0, D1, D2> {
    pub store: ThreeReplicaMetadataStore<D0, D1, D2>,
    pub fs_uuid: FsUuid,
    pub sequence: u64,
    pub previous_digest: [u8; 32],
}

#[cfg(not(test))]
impl<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice> PhysicalFrontierBackend<D0, D1, D2> {
    pub fn persist_record(&mut self, next: DataId) -> Result<(), Replica3nError> {
        let sequence = self.sequence.checked_add(1).ok_or(Replica3nError {
            replica: 0,
            stage: super::replica_3n::Replica3nStage::Write,
            reason: "frontier sequence overflow",
        })?;
        let mut record = FrontierJournalRecord {
            fs_uuid: self.fs_uuid,
            sequence,
            next,
            previous_digest: self.previous_digest,
            record_digest: [0; 32],
        };
        record.record_digest = Sha256::digest(record.encode()).into();
        self.store.write_record(
            FRONTIER_LBA + self.sequence * SECTORS_PER_RECORD,
            &record.encode(),
        )?;
        self.sequence = sequence;
        self.previous_digest = record.record_digest;
        Ok(())
    }
}

#[cfg(not(test))]
impl<D0: BlockDevice, D1: BlockDevice, D2: BlockDevice> FrontierPersistence
    for PhysicalFrontierBackend<D0, D1, D2>
{
    fn load_frontier(&mut self) -> Result<FrontierRecord, ()> {
        if self.sequence == 0 {
            return Err(());
        }
        let mut bytes = [0u8; METADATA_RECORD_BYTES];
        self.store
            .read_record(
                FRONTIER_LBA + (self.sequence - 1) * SECTORS_PER_RECORD,
                &mut bytes,
            )
            .map_err(|_| ())?;
        let record = FrontierJournalRecord::decode(&bytes)?;
        if record.fs_uuid != self.fs_uuid {
            return Err(());
        }
        self.previous_digest = record.record_digest;
        Ok(FrontierRecord {
            next: record.next,
            state: FrontierState::Confirmed,
            recovered_from_old_snapshot: false,
        })
    }

    fn persist_frontier(&mut self, next: DataId) -> Result<(), ()> {
        self.persist_record(next).map_err(|_| ())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontierJournalRecord {
    pub fs_uuid: FsUuid,
    pub sequence: u64,
    pub next: DataId,
    pub previous_digest: [u8; 32],
    pub record_digest: [u8; 32],
}

pub trait TrustedHighWaterWitness {
    fn high_water(&mut self, fs_uuid: FsUuid) -> Result<DataId, ()>;
}

pub struct WitnessedFrontier<B, W> {
    pub backend: B,
    pub witness: W,
    pub fs_uuid: FsUuid,
}
impl<B: FrontierPersistence, W: TrustedHighWaterWitness> FrontierPersistence
    for WitnessedFrontier<B, W>
{
    fn load_frontier(&mut self) -> Result<FrontierRecord, ()> {
        let local = self.backend.load_frontier()?;
        let high = self.witness.high_water(self.fs_uuid)?;
        if local.next < high {
            return Ok(FrontierRecord {
                next: local.next,
                state: FrontierState::Unknown,
                recovered_from_old_snapshot: false,
            });
        }
        Ok(local)
    }
    fn persist_frontier(&mut self, next: DataId) -> Result<(), ()> {
        self.backend.persist_frontier(next)
    }
}
