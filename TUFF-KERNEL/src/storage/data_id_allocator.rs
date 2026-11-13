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
    ReadOnly,
}
pub trait FrontierPersistence {
    fn load_frontier(&mut self) -> Result<FrontierRecord, ()>;
    fn persist_frontier(&mut self, next: DataId) -> Result<(), ()>;
}
pub struct DataIdAllocator<B: FrontierPersistence> {
    backend: B,
    next: DataId,
    state: FrontierState,
    read_only: bool,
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
                    read_only: false,
                }
            }
            _ => Self {
                backend,
                next: DataId(0),
                state: FrontierState::Unknown,
                read_only: false,
            },
        }
    }

    pub fn restore_confirmed(backend: B, next: DataId) -> Self {
        Self {
            backend,
            next,
            state: FrontierState::Confirmed,
            read_only: false,
        }
    }
    pub fn state(&self) -> FrontierState {
        self.state
    }

    pub fn frontier_confirmed(&self) -> bool {
        self.state == FrontierState::Confirmed
    }

    pub fn enter_read_only(&mut self) {
        self.read_only = true;
        self.state = FrontierState::Unknown;
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
    pub fn allocate(&mut self) -> Result<DataId, AllocationError> {
        if self.read_only {
            return Err(AllocationError::ReadOnly);
        }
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
