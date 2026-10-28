use super::genesis_identity::DataId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NError {
    CrRequired,
    NoPending,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NState {
    pub committed: Option<DataId>,
    pub pending: [Option<DataId>; 5],
}
impl NState {
    pub const fn new() -> Self {
        Self {
            committed: None,
            pending: [None; 5],
        }
    }
    pub fn add_pending(&mut self, id: DataId) -> Result<u8, NError> {
        for (i, x) in self.pending.iter_mut().enumerate() {
            if x.is_none() {
                *x = Some(id);
                return Ok((i + 1) as u8);
            }
        }
        Err(NError::CrRequired)
    }
    pub fn commit(&mut self) -> Result<(), NError> {
        let x = self
            .pending
            .iter()
            .rev()
            .find_map(|x| *x)
            .ok_or(NError::NoPending)?;
        self.committed = Some(x);
        self.pending = [None; 5];
        Ok(())
    }
    pub fn reject(&mut self) -> Result<(), NError> {
        if self.pending.iter().all(Option::is_none) {
            return Err(NError::NoPending);
        }
        self.pending = [None; 5];
        Ok(())
    }

    pub fn pending_count(&self) -> u8 {
        self.pending.iter().filter(|x| x.is_some()).count() as u8
    }
    pub fn committed(&self) -> Option<DataId> {
        self.committed
    }
}
