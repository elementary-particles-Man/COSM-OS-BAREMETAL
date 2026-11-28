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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenHandle {
    pub handle_id: u64,
    pub target_data_id: DataId,
    pub original_mode: OpenMode,
    pub authority_generation: u64,
    pub state: HandleState,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_survives_revalidation_without_permission_escalation() {
        let handle = OpenHandle::open(1, DataId(42), OpenMode::ReadOnly, 7);
        assert_eq!(handle.target_data_id, DataId(42));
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
}
