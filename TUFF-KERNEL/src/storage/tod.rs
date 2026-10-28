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
}
