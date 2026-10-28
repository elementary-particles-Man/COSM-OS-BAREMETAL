use super::genesis_identity::DataId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FmcLocator {
    pub lba: u64,
    pub generation: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodError {
    Duplicate,
    Missing,
    Full,
}
pub struct TodDirectory {
    entries: alloc::vec::Vec<(DataId, FmcLocator)>,
}
impl TodDirectory {
    pub fn new() -> Self {
        Self {
            entries: alloc::vec::Vec::new(),
        }
    }
    pub fn publish(&mut self, id: DataId, loc: FmcLocator) -> Result<(), TodError> {
        if self.entries.iter().any(|(x, _)| *x == id) {
            return Err(TodError::Duplicate);
        };
        self.entries.push((id, loc));
        Ok(())
    }
    pub fn current(&self, id: DataId) -> Result<FmcLocator, TodError> {
        self.entries
            .iter()
            .find(|(x, _)| *x == id)
            .map(|(_, l)| *l)
            .ok_or(TodError::Missing)
    }

    pub fn encode_page(&self) -> Result<[u8; 4096], TodError> {
        if self.entries.len() > 255 {
            return Err(TodError::Full);
        }
        let mut out = [0u8; 4096];
        out[..4].copy_from_slice(b"TOD1");
        out[4] = self.entries.len() as u8;
        for (index, (id, locator)) in self.entries.iter().enumerate() {
            let start = 8 + index * 24;
            if start + 24 > out.len() {
                return Err(TodError::Full);
            }
            out[start..start + 8].copy_from_slice(&id.0.to_le_bytes());
            out[start + 8..start + 16].copy_from_slice(&locator.lba.to_le_bytes());
            out[start + 16..start + 24].copy_from_slice(&locator.generation.to_le_bytes());
        }
        Ok(out)
    }

    pub fn decode_page(bytes: &[u8; 4096]) -> Result<Self, TodError> {
        if &bytes[..4] != b"TOD1" {
            return Err(TodError::Missing);
        }
        let count = bytes[4] as usize;
        if 8 + count * 24 > bytes.len() {
            return Err(TodError::Full);
        }
        let mut directory = Self::new();
        for index in 0..count {
            let start = 8 + index * 24;
            let id = DataId(u64::from_le_bytes(
                bytes[start..start + 8].try_into().unwrap(),
            ));
            let locator = FmcLocator {
                lba: u64::from_le_bytes(bytes[start + 8..start + 16].try_into().unwrap()),
                generation: u64::from_le_bytes(bytes[start + 16..start + 24].try_into().unwrap()),
            };
            directory.publish(id, locator)?;
        }
        Ok(directory)
    }
}
