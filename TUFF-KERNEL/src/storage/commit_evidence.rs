use super::genesis_identity::{DataId, FsUuid};
use sha2::{Digest, Sha256};
pub const EVIDENCE_BYTES: usize = 4096;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitEvidence {
    pub fs_uuid: FsUuid,
    pub transaction_id: u64,
    pub data_id: DataId,
    pub generation: u64,
    pub previous_digest: [u8; 32],
    pub fmc_lba: u64,
    pub fmc_digest: [u8; 32],
    pub tod_lba: u64,
    pub tod_digest: [u8; 32],
    pub frontier_high_water: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceError {
    Invalid,
    DigestMismatch,
}
impl CommitEvidence {
    pub fn encode(&self) -> [u8; EVIDENCE_BYTES] {
        let mut b = [0; EVIDENCE_BYTES];
        b[..4].copy_from_slice(b"CEV1");
        b[4..20].copy_from_slice(&self.fs_uuid.0);
        b[20..28].copy_from_slice(&self.transaction_id.to_le_bytes());
        b[28..36].copy_from_slice(&self.data_id.0.to_le_bytes());
        b[36..44].copy_from_slice(&self.generation.to_le_bytes());
        b[44..76].copy_from_slice(&self.previous_digest);
        b[76..84].copy_from_slice(&self.fmc_lba.to_le_bytes());
        b[84..116].copy_from_slice(&self.fmc_digest);
        b[116..124].copy_from_slice(&self.tod_lba.to_le_bytes());
        b[124..156].copy_from_slice(&self.tod_digest);
        b[156..164].copy_from_slice(&self.frontier_high_water.to_le_bytes());
        let d = Self::digest_bytes(&b);
        b[164..196].copy_from_slice(&d);
        b
    }
    pub fn decode(b: &[u8; EVIDENCE_BYTES]) -> Result<Self, EvidenceError> {
        if &b[..4] != b"CEV1" {
            return Err(EvidenceError::Invalid);
        };
        let mut z = *b;
        let stored: [u8; 32] = z[164..196].try_into().unwrap();
        z[164..196].fill(0);
        if Self::digest_bytes(&z) != stored {
            return Err(EvidenceError::DigestMismatch);
        };
        Ok(Self {
            fs_uuid: FsUuid(b[4..20].try_into().unwrap()),
            transaction_id: u64::from_le_bytes(b[20..28].try_into().unwrap()),
            data_id: DataId(u64::from_le_bytes(b[28..36].try_into().unwrap())),
            generation: u64::from_le_bytes(b[36..44].try_into().unwrap()),
            previous_digest: b[44..76].try_into().unwrap(),
            fmc_lba: u64::from_le_bytes(b[76..84].try_into().unwrap()),
            fmc_digest: b[84..116].try_into().unwrap(),
            tod_lba: u64::from_le_bytes(b[116..124].try_into().unwrap()),
            tod_digest: b[124..156].try_into().unwrap(),
            frontier_high_water: u64::from_le_bytes(b[156..164].try_into().unwrap()),
        })
    }
    pub fn digest(&self) -> [u8; 32] {
        Self::digest_bytes(&self.encode())
    }
    fn digest_bytes(b: &[u8; EVIDENCE_BYTES]) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b);
        h.finalize().into()
    }
}
