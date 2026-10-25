use crate::security::s::{effective_permission, ExecSec, SecId, SecPermission, UserSec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JGenerationState {
    pub current_generation: u64,
    pub object_secid: SecId,
    pub pending_count: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationDecision {
    Allowed,
    NotAdmin,
    PendingExists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationUpdateError {
    BackendError,
    InvalidPendingCount,
    GenerationOverflow,
}

pub trait JGenerationBackend<ResourceKey> {
    fn load_generation(&self, key: &ResourceKey)
        -> Result<JGenerationState, GenerationUpdateError>;
    fn store_generation(
        &mut self,
        key: &ResourceKey,
        state: JGenerationState,
    ) -> Result<(), GenerationUpdateError>;
}

pub fn request_generation_update<ResourceKey, Backend>(
    user_sec: &UserSec,
    exec_sec: &ExecSec,
    resource_key: &ResourceKey,
    backend: &mut Backend,
) -> Result<GenerationDecision, GenerationUpdateError>
where
    Backend: JGenerationBackend<ResourceKey>,
{
    let state = backend.load_generation(resource_key)?;
    if state.pending_count > 5 {
        return Err(GenerationUpdateError::InvalidPendingCount);
    }
    if effective_permission(user_sec, exec_sec, state.object_secid) != SecPermission::Admin {
        return Ok(GenerationDecision::NotAdmin);
    }
    if state.pending_count != 0 {
        return Ok(GenerationDecision::PendingExists);
    }
    let new_state = JGenerationState {
        current_generation: state
            .current_generation
            .checked_add(1)
            .ok_or(GenerationUpdateError::GenerationOverflow)?,
        ..state
    };
    backend.store_generation(resource_key, new_state)?;
    Ok(GenerationDecision::Allowed)
}
