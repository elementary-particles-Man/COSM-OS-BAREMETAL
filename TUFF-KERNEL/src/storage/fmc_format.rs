use super::genesis_identity::{DataId, FsUuid};
pub const FMC_BYTES: usize = 4096;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FmcControlSnapshot {
    pub identity: super::genesis_identity::ObjectIdentity,
    pub generation: u64,
    pub secid: u8,
    pub j_generation: u64,
    pub last_marker: u64,
    pub pending_count: u8,
    pub committed_ref: Option<DataId>,
    pub pending_refs: [Option<DataId>; 5],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmcError {
    Invalid,
    Unsupported,
    Overflow,
    TooManyPending,
}
impl FmcControlSnapshot {
    pub fn encode(&self) -> Result<[u8; FMC_BYTES], FmcError> {
        if self.pending_count > 5 {
            return Err(FmcError::TooManyPending);
        }
        let mut b = [0; FMC_BYTES];
        b[..4].copy_from_slice(b"FMC1");
        b[4..20].copy_from_slice(&self.identity.fs_uuid.0);
        b[20..28].copy_from_slice(&self.identity.data_id.0.to_le_bytes());
        b[28..36].copy_from_slice(&self.generation.to_le_bytes());
        b[36] = self.secid;
        b[37..45].copy_from_slice(&self.j_generation.to_le_bytes());
        b[45..53].copy_from_slice(&self.last_marker.to_le_bytes());
        b[53] = self.pending_count;
        if let Some(id) = self.committed_ref {
            b[54] = 1;
            b[55..63].copy_from_slice(&id.0.to_le_bytes());
        }
        for (i, id) in self.pending_refs.iter().enumerate() {
            let at = 64 + i * 9;
            if let Some(id) = id {
                b[at] = 1;
                b[at + 1..at + 9].copy_from_slice(&id.0.to_le_bytes());
            }
        }
        Ok(b)
    }
    pub fn decode(b: &[u8; FMC_BYTES]) -> Result<Self, FmcError> {
        if &b[..4] != b"FMC1" {
            return Err(FmcError::Invalid);
        };
        let p = b[53];
        if p > 5 {
            return Err(FmcError::TooManyPending);
        };
        let committed_ref = match b[54] {
            0 => None,
            1 => Some(DataId(u64::from_le_bytes(b[55..63].try_into().unwrap()))),
            _ => return Err(FmcError::Invalid),
        };
        let mut pending_refs = [None; 5];
        for (i, slot) in pending_refs.iter_mut().enumerate() {
            let at = 64 + i * 9;
            *slot = match b[at] {
                0 => None,
                1 => Some(DataId(u64::from_le_bytes(
                    b[at + 1..at + 9].try_into().unwrap(),
                ))),
                _ => return Err(FmcError::Invalid),
            };
        }
        Ok(Self {
            identity: super::genesis_identity::ObjectIdentity::new(
                FsUuid(b[4..20].try_into().unwrap()),
                DataId(u64::from_le_bytes(b[20..28].try_into().unwrap())),
            ),
            generation: u64::from_le_bytes(b[28..36].try_into().unwrap()),
            secid: b[36],
            j_generation: u64::from_le_bytes(b[37..45].try_into().unwrap()),
            last_marker: u64::from_le_bytes(b[45..53].try_into().unwrap()),
            pending_count: p,
            committed_ref,
            pending_refs,
        })
    }
    pub fn next_generation(&self) -> Result<u64, FmcError> {
        self.generation.checked_add(1).ok_or(FmcError::Overflow)
    }
}
