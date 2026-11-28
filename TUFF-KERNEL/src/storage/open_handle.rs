use super::genesis_identity::DataId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    ReadOnly,
    ReadWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleState {
    Active,
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleError {
    Stale,
    AccessDenied,
    GenerationRegression,
}

/// Logical OpenHandle contract. It carries identity, never a permanent grant.
#[derive(Debug, PartialEq, Eq)]
pub struct OpenHandle {
    handle_id: u64,
    target_data_id: DataId,
    original_mode: OpenMode,
    authority_generation: u64,
    state: HandleState,
}

impl OpenHandle {
    pub const fn open(
        handle_id: u64,
        target_data_id: DataId,
        original_mode: OpenMode,
        authority_generation: u64,
    ) -> Self {
        Self {
            handle_id,
            target_data_id,
            original_mode,
            authority_generation,
            state: HandleState::Active,
        }
    }

    pub const fn is_stale(&self) -> bool {
        matches!(self.state, HandleState::Stale)
    }

    pub const fn handle_id(&self) -> u64 { self.handle_id }
    pub const fn target_data_id(&self) -> DataId { self.target_data_id }
    pub const fn original_mode(&self) -> OpenMode { self.original_mode }

    pub fn revalidate(
        &self,
        current_generation: u64,
        current_mode: Option<OpenMode>,
    ) -> Result<OpenMode, HandleError> {
        if self.is_stale() {
            return Err(HandleError::Stale);
        }
        if current_generation < self.authority_generation {
            return Err(HandleError::GenerationRegression);
        }
        let mode = current_mode.ok_or(HandleError::AccessDenied)?;
        Ok(match (self.original_mode, mode) {
            (OpenMode::ReadOnly, _) => OpenMode::ReadOnly,
            (OpenMode::ReadWrite, OpenMode::ReadWrite) => OpenMode::ReadWrite,
            (OpenMode::ReadWrite, OpenMode::ReadOnly) => OpenMode::ReadOnly,
        })
    }

    pub fn revoke(&mut self, new_generation: u64) -> Result<(), HandleError> {
        if new_generation < self.authority_generation {
            return Err(HandleError::GenerationRegression);
        }
        self.authority_generation = new_generation;
        self.state = HandleState::Stale;
        Ok(())
    }
}

#[derive(Debug)]
pub struct HandleTable { next_id: u64, handles: alloc::vec::Vec<OpenHandle> }

impl HandleTable {
    pub const fn new() -> Self { Self { next_id: 1, handles: alloc::vec::Vec::new() } }
    pub fn open(&mut self, target: DataId, mode: OpenMode, generation: u64) -> Result<u64, HandleError> {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).ok_or(HandleError::GenerationRegression)?;
        self.handles.push(OpenHandle::open(id, target, mode, generation));
        Ok(id)
    }
    pub fn duplicate(&mut self, id: u64) -> Result<u64, HandleError> {
        let source = self.handles.iter().find(|handle| handle.handle_id == id).ok_or(HandleError::Stale)?;
        if source.is_stale() { return Err(HandleError::Stale); }
        let target = source.target_data_id;
        let mode = source.original_mode;
        let generation = source.authority_generation;
        self.open(target, mode, generation)
    }
    pub fn revoke_target(&mut self, target: DataId, generation: u64) -> Result<(), HandleError> {
        if self.handles.iter().any(|handle| handle.target_data_id == target
            && generation < handle.authority_generation) {
            return Err(HandleError::GenerationRegression);
        }
        for handle in self.handles.iter_mut().filter(|handle| handle.target_data_id == target) {
            let _ = handle.revoke(generation);
        }
        Ok(())
    }
    pub fn get(&self, id: u64) -> Option<&OpenHandle> { self.handles.iter().find(|handle| handle.handle_id == id) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_survives_revalidation_without_permission_escalation() {
        let handle = OpenHandle::open(1, DataId(42), OpenMode::ReadOnly, 7);
        assert_eq!(handle.target_data_id(), DataId(42));
        assert_eq!(handle.revalidate(7, Some(OpenMode::ReadWrite)), Ok(OpenMode::ReadOnly));
        assert_eq!(handle.revalidate(8, Some(OpenMode::ReadOnly)), Ok(OpenMode::ReadOnly));
        assert_eq!(handle.revalidate(8, None), Err(HandleError::AccessDenied));
    }

    #[test]
    fn revoke_stales_handle_and_rejects_old_generation() {
        let mut handle = OpenHandle::open(2, DataId(9), OpenMode::ReadWrite, 3);
        assert_eq!(handle.revoke(4), Ok(()));
        assert!(handle.is_stale());
        assert_eq!(handle.revalidate(4, Some(OpenMode::ReadWrite)), Err(HandleError::Stale));
        assert_eq!(handle.revoke(2), Err(HandleError::GenerationRegression));
    }

    #[test]
    fn stale_handle_cannot_be_duplicated_and_revoke_is_atomic() {
        let mut table = HandleTable::new();
        let first = table.open(DataId(7), OpenMode::ReadWrite, 5).unwrap();
        let second = table.duplicate(first).unwrap();
        assert_eq!(table.revoke_target(DataId(7), 4), Err(HandleError::GenerationRegression));
        assert!(!table.get(first).unwrap().is_stale());
        assert!(!table.get(second).unwrap().is_stale());
        table.revoke_target(DataId(7), 6).unwrap();
        assert_eq!(table.duplicate(first), Err(HandleError::Stale));
        assert_eq!(table.duplicate(second), Err(HandleError::Stale));
    }
}
