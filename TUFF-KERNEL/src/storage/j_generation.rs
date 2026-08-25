#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JGenerationState {
    pub current_generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationDecision {
    Allowed,
    NotFolderAdmin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationUpdateError {
    ResolverError,
    BackendError,
    GenerationOverflow,
}

pub trait FolderAdminResolver<Subject, FolderKey> {
    fn is_folder_admin(
        &self,
        subject: &Subject,
        folder_key: &FolderKey,
    ) -> Result<bool, GenerationUpdateError>;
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

pub fn request_generation_update<Subject, FolderKey, ResourceKey, Resolver, Backend>(
    subject: &Subject,
    folder_key: &FolderKey,
    resource_key: &ResourceKey,
    resolver: &Resolver,
    backend: &mut Backend,
) -> Result<GenerationDecision, GenerationUpdateError>
where
    Resolver: FolderAdminResolver<Subject, FolderKey>,
    Backend: JGenerationBackend<ResourceKey>,
{
    let is_admin = resolver.is_folder_admin(subject, folder_key)?;

    if !is_admin {
        return Ok(GenerationDecision::NotFolderAdmin);
    }

    let state = backend.load_generation(resource_key)?;
    let new_gen = state
        .current_generation
        .checked_add(1)
        .ok_or(GenerationUpdateError::GenerationOverflow)?;

    let new_state = JGenerationState {
        current_generation: new_gen,
    };

    backend.store_generation(resource_key, new_state)?;

    Ok(GenerationDecision::Allowed)
}
