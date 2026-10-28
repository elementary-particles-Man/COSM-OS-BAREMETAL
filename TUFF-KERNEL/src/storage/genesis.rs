use super::genesis_identity::FsUuid;

pub const GENESIS_BYTES: usize = 4096;
const MAGIC: &[u8; 8] = b"TUFFGEN1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenesisRecord {
    pub fs_uuid: FsUuid,
    pub block_size: u32,
    pub replica_count: u8,
    pub version: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenesisError {
    Invalid,
    Unsupported,
    Mismatch,
}

impl GenesisRecord {
    pub const fn new(fs_uuid: FsUuid) -> Self {
        Self {
            fs_uuid,
            block_size: 4096,
            replica_count: 3,
            version: 1,
        }
    }
    pub fn encode(&self) -> [u8; GENESIS_BYTES] {
        let mut out = [0u8; GENESIS_BYTES];
        out[..8].copy_from_slice(MAGIC);
        out[8..10].copy_from_slice(&self.version.to_le_bytes());
        out[10..26].copy_from_slice(&self.fs_uuid.0);
        out[26..30].copy_from_slice(&self.block_size.to_le_bytes());
        out[30] = self.replica_count;
        out
    }
    pub fn decode(bytes: &[u8; GENESIS_BYTES]) -> Result<Self, GenesisError> {
        if &bytes[..8] != MAGIC {
            return Err(GenesisError::Invalid);
        }
        let version = u16::from_le_bytes(bytes[8..10].try_into().unwrap());
        if version != 1 {
            return Err(GenesisError::Unsupported);
        }
        let block_size = u32::from_le_bytes(bytes[26..30].try_into().unwrap());
        if block_size != 4096 || bytes[30] != 3 {
            return Err(GenesisError::Invalid);
        }
        Ok(Self {
            fs_uuid: FsUuid(bytes[10..26].try_into().unwrap()),
            block_size,
            replica_count: bytes[30],
            version,
        })
    }
    pub fn require_equal(records: &[Self; 3]) -> Result<Self, GenesisError> {
        if records[0] == records[1] && records[0] == records[2] {
            Ok(records[0])
        } else {
            Err(GenesisError::Mismatch)
        }
    }
}
