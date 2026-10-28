use super::genesis_identity::DataId;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontierState {
    Confirmed,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrontierRecord {
    pub next: DataId,
    pub state: FrontierState,
    pub recovered_from_old_snapshot: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllocationError {
    FrontierUnknown,
    PersistenceFailed,
    Overflow,
}
pub trait FrontierPersistence {
    fn load_frontier(&mut self) -> Result<FrontierRecord, ()>;
    fn persist_frontier(&mut self, next: DataId) -> Result<(), ()>;
}
pub struct DataIdAllocator<B: FrontierPersistence> {
    backend: B,
    next: DataId,
    state: FrontierState,
}
impl<B: FrontierPersistence> DataIdAllocator<B> {
    pub fn load(mut backend: B) -> Self {
        match backend.load_frontier() {
            Ok(record)
                if record.state == FrontierState::Confirmed
                    && !record.recovered_from_old_snapshot =>
            {
                Self {
                    backend,
                    next: record.next,
                    state: FrontierState::Confirmed,
                }
            }
            _ => Self {
                backend,
                next: DataId(0),
                state: FrontierState::Unknown,
            },
        }
    }
    pub fn state(&self) -> FrontierState {
        self.state
    }
    pub fn allocate(&mut self) -> Result<DataId, AllocationError> {
        if self.state != FrontierState::Confirmed {
            return Err(AllocationError::FrontierUnknown);
        }
        let issued = self.next;
        let next = DataId(issued.0.checked_add(1).ok_or(AllocationError::Overflow)?);
        self.backend
            .persist_frontier(next)
            .map_err(|_| AllocationError::PersistenceFailed)?;
        self.next = next;
        Ok(issued)
    }
}
