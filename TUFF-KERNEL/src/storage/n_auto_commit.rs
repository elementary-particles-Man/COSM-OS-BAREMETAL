use super::n_state::{NFactor, NStateBackend, NStateError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NAutoCommitPolicy {
    pub factor: NFactor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NAutoCommitDecision<SetId> {
    Committed { reclaim_old: SetId },
}

#[derive(Debug, PartialEq, Eq)]
pub enum NAutoCommitExecutionError<PrepareError, BackendError, SetId> {
    Load(BackendError),
    State(NStateError),
    Prepare(PrepareError),
    Store {
        error: BackendError,
        candidate: SetId,
    },
}

pub fn execute_verified_auto_commit<ResourceKey, SetId, PrepareFn, PrepareError, Backend>(
    resource_key: &ResourceKey,
    policy: NAutoCommitPolicy,
    backend: &mut Backend,
    prepare_verified_candidate: PrepareFn,
) -> Result<
    NAutoCommitDecision<SetId>,
    NAutoCommitExecutionError<PrepareError, Backend::Error, SetId>,
>
where
    SetId: Clone,
    PrepareFn: FnOnce(NAutoCommitPolicy) -> Result<SetId, PrepareError>,
    Backend: NStateBackend<ResourceKey, SetId>,
{
    let mut state = backend
        .load_state(resource_key)
        .map_err(NAutoCommitExecutionError::Load)?;
    state
        .validate_auto_commit_ready()
        .map_err(NAutoCommitExecutionError::State)?;
    let candidate =
        prepare_verified_candidate(policy).map_err(NAutoCommitExecutionError::Prepare)?;
    let candidate_on_store_failure = candidate.clone();
    let old_committed = state
        .transition_auto_commit_verified(candidate)
        .map_err(NAutoCommitExecutionError::State)?;
    backend.store_state(resource_key, &state).map_err(|error| {
        NAutoCommitExecutionError::Store {
            error,
            candidate: candidate_on_store_failure,
        }
    })?;
    Ok(NAutoCommitDecision::Committed {
        reclaim_old: old_committed,
    })
}
