use crate::security::s::{effective_permission, ExecSec, SecId, SecPermission, UserSec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JGenerationState {
    pub current_generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationDecision {
    Allowed,
    PermissionDenied,
    PendingNotEmpty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationUpdateError {
    BackendError,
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

/// Requests a pure J Generation increment according to V3 P1/C1 authority rules:
/// 1. Generation Authority is bound to Target DataID and Current FMC Object.SECID.
/// 2. EffectivePermission(USER, EXEC, Object.SECID) must equal Admin (3 / 0b11).
/// 3. Both USER-Sec and EXEC-Sec for Object.SECID must be Admin.
/// 4. pending_count must equal zero.
/// 5. Checked increment: generation + 1, rejects overflow without mutation.
/// 6. Rejection (PermissionDenied, PendingNotEmpty, or GenerationOverflow) NEVER mutates the backend.
pub fn request_generation_update<ResourceKey, Backend>(
    user_sec: &UserSec,
    exec_sec: &ExecSec,
    object_secid: SecId,
    pending_count: usize,
    target_data_id: &ResourceKey,
    backend: &mut Backend,
) -> Result<GenerationDecision, GenerationUpdateError>
where
    Backend: JGenerationBackend<ResourceKey>,
{
    // Check EffectivePermission == Admin (requires both User and Exec to have Admin on object_secid)
    let eff = effective_permission(user_sec, exec_sec, object_secid);
    if eff != SecPermission::Admin {
        return Ok(GenerationDecision::PermissionDenied);
    }

    // Check pending_count == 0
    if pending_count != 0 {
        return Ok(GenerationDecision::PendingNotEmpty);
    }

    // Load current generation from backend
    let state = backend.load_generation(target_data_id)?;
    let new_gen = state
        .current_generation
        .checked_add(1)
        .ok_or(GenerationUpdateError::GenerationOverflow)?;

    let new_state = JGenerationState {
        current_generation: new_gen,
    };

    backend.store_generation(target_data_id, new_state)?;

    Ok(GenerationDecision::Allowed)
}
