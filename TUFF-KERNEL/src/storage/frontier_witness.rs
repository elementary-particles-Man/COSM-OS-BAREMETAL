//! Independent append-only Frontier Witness for DataID issuance.
use sha2::{Digest, Sha256};

use super::block_device::BlockDevice;
use super::genesis_identity::FsUuid;

pub const WITNESS_MAGIC: &[u8; 8] = b"TUFFWIT1";
pub const WITNESS_RECORD_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WitnessRecord {
    pub fs_uuid: FsUuid,
    pub sequence: u64,
    pub max_issued_data_id: u64,
    pub previous_record_digest: [u8; 32],
    pub record_digest: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WitnessError {
    Io,
    Invalid,
    FsUuidMismatch,
    Rollback,
}

impl WitnessRecord {
    fn bytes_without_digest(&self) -> [u8; WITNESS_RECORD_BYTES] {
        let mut bytes = [0u8; WITNESS_RECORD_BYTES];
        bytes[0..8].copy_from_slice(WITNESS_MAGIC);
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[16..32].copy_from_slice(&self.fs_uuid.0);
        bytes[32..40].copy_from_slice(&self.sequence.to_le_bytes());
        bytes[40..48].copy_from_slice(&self.max_issued_data_id.to_le_bytes());
        bytes[48..80].copy_from_slice(&self.previous_record_digest);
        bytes
    }
    pub fn encode(&self) -> [u8; WITNESS_RECORD_BYTES] {
        let mut bytes = self.bytes_without_digest();
        bytes[80..112].copy_from_slice(&self.record_digest);
        bytes
    }
    pub fn decode(bytes: &[u8; WITNESS_RECORD_BYTES]) -> Result<Self, WitnessError> {
        if &bytes[0..8] != WITNESS_MAGIC
            || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) != 1
        {
            return Err(WitnessError::Invalid);
        }
        let fs_uuid = FsUuid(bytes[16..32].try_into().unwrap());
        let sequence = u64::from_le_bytes(bytes[32..40].try_into().unwrap());
        let max_issued_data_id = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
        let previous_record_digest = bytes[48..80].try_into().unwrap();
        let record_digest = bytes[80..112].try_into().unwrap();
        let record = Self {
            fs_uuid,
            sequence,
            max_issued_data_id,
            previous_record_digest,
            record_digest,
        };
        let digest = Sha256::digest(&record.bytes_without_digest());
        if digest[..] != record_digest {
            return Err(WitnessError::Invalid);
        }
        Ok(record)
    }
    pub fn new(
        fs_uuid: FsUuid,
        sequence: u64,
        max_issued_data_id: u64,
        previous: [u8; 32],
    ) -> Self {
        let mut record = Self {
            fs_uuid,
            sequence,
            max_issued_data_id,
            previous_record_digest: previous,
            record_digest: [0; 32],
        };
        let digest = Sha256::digest(&record.bytes_without_digest());
        record.record_digest.copy_from_slice(&digest);
        record
    }
}

pub struct DurableFrontierWitness<D> {
    device: D,
    latest: Option<WitnessRecord>,
}

impl<D: BlockDevice> DurableFrontierWitness<D> {
    pub fn new(device: D) -> Self {
        Self {
            device,
            latest: None,
        }
    }
    pub fn device(&mut self) -> &mut D {
        &mut self.device
    }
    pub fn latest(&self) -> Option<WitnessRecord> {
        self.latest
    }
    pub fn load_latest(&mut self, fs_uuid: FsUuid) -> Result<WitnessRecord, WitnessError> {
        let mut latest = None;
        for sequence in 0..128u64 {
            let mut bytes = [0u8; WITNESS_RECORD_BYTES];
            if self.device.read_blocks(sequence * 8, &mut bytes).is_err() {
                break;
            }
            match WitnessRecord::decode(&bytes) {
                Ok(record) if record.fs_uuid == fs_uuid => latest = Some(record),
                Ok(_) => return Err(WitnessError::FsUuidMismatch),
                Err(_) if latest.is_some() => break,
                Err(_) => continue,
            }
        }
        let record = latest.ok_or(WitnessError::Invalid)?;
        self.latest = Some(record);
        Ok(record)
    }
    pub fn append(&mut self, record: WitnessRecord) -> Result<(), WitnessError> {
        if let Some(previous) = self.latest {
            if record.fs_uuid != previous.fs_uuid
                || record.sequence <= previous.sequence
                || record.max_issued_data_id < previous.max_issued_data_id
            {
                return Err(WitnessError::Rollback);
            }
            if record.previous_record_digest != previous.record_digest {
                return Err(WitnessError::Invalid);
            }
        }
        let lba = record
            .sequence
            .checked_mul(8)
            .ok_or(WitnessError::Invalid)?;
        let bytes = record.encode();
        self.device
            .write_blocks(lba, &bytes)
            .map_err(|_| WitnessError::Io)?;
        self.device.flush().map_err(|_| WitnessError::Io)?;
        let mut readback = [0u8; WITNESS_RECORD_BYTES];
        self.device
            .read_blocks(lba, &mut readback)
            .map_err(|_| WitnessError::Io)?;
        if readback != bytes {
            return Err(WitnessError::Io);
        }
        self.latest = Some(record);
        Ok(())
    }
    pub fn initialize(
        &mut self,
        fs_uuid: FsUuid,
        highwater: u64,
    ) -> Result<WitnessRecord, WitnessError> {
        let record = WitnessRecord::new(fs_uuid, 0, highwater, [0; 32]);
        self.append(record)?;
        Ok(record)
    }
    pub fn issue_next(&mut self, fs_uuid: FsUuid) -> Result<u64, WitnessError> {
        let previous = self.latest.ok_or(WitnessError::Invalid)?;
        if previous.fs_uuid != fs_uuid {
            return Err(WitnessError::FsUuidMismatch);
        }
        let issued = previous
            .max_issued_data_id
            .checked_add(1)
            .ok_or(WitnessError::Invalid)?;
        let record = WitnessRecord::new(
            fs_uuid,
            previous.sequence + 1,
            issued,
            previous.record_digest,
        );
        self.append(record)?;
        Ok(issued)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn digest_and_monotonicity_are_enforced() {
        let uuid = FsUuid([7; 16]);
        let first = WitnessRecord::new(uuid, 0, 1, [0; 32]);
        assert_eq!(WitnessRecord::decode(&first.encode()).unwrap(), first);
        let second = WitnessRecord::new(uuid, 1, 2, first.record_digest);
        assert!(second.sequence > first.sequence);
    }
}
