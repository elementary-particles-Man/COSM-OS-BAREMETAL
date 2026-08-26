use alloc::vec::Vec;

use super::n_state::{NCrPolicy, NStateBackend, NStateError, NTransitionOutcome};
use super::resource_glob::{GlobError, GlobPattern};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NCrOperation {
    Commit,
    Reject,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NCrDecision<SetId> {
    Applied { reclaim_candidates: Vec<SetId> },
    NoPending,
    NotAuthorized,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NCrExecutionError<AuthorityError, BackendError> {
    Authority(AuthorityError),
    Load(BackendError),
    State(NStateError),
    Store(BackendError),
}

#[derive(Debug, PartialEq, Eq)]
pub enum NCrTargetError<ResolverError> {
    Pattern(GlobError),
    Resolver(ResolverError),
}

pub trait NCrAuthorityResolver<Subject, ResourceKey> {
    type Error;

    fn has_resource_admin_11(
        &self,
        subject: &Subject,
        resource_key: &ResourceKey,
    ) -> Result<bool, Self::Error>;
}

pub trait NCrTargetResolver<Subject, ResourceKey> {
    type Error;

    fn resolve_visible_targets(
        &self,
        subject: &Subject,
        pattern: &GlobPattern,
    ) -> Result<Vec<ResourceKey>, Self::Error>;
}

pub fn resolve_cr_targets<Subject, ResourceKey, Resolver>(
    subject: &Subject,
    pattern_text: &str,
    resolver: &Resolver,
) -> Result<Vec<ResourceKey>, NCrTargetError<Resolver::Error>>
where
    Resolver: NCrTargetResolver<Subject, ResourceKey>,
{
    let pattern = GlobPattern::parse(pattern_text).map_err(NCrTargetError::Pattern)?;
    resolver
        .resolve_visible_targets(subject, &pattern)
        .map_err(NCrTargetError::Resolver)
}

pub fn execute_single_resource_cr<Subject, ResourceKey, SetId, Authority, Backend>(
    subject: &Subject,
    resource_key: &ResourceKey,
    policy: NCrPolicy,
    operation: NCrOperation,
    authority: &Authority,
    backend: &mut Backend,
) -> Result<NCrDecision<SetId>, NCrExecutionError<Authority::Error, Backend::Error>>
where
    Authority: NCrAuthorityResolver<Subject, ResourceKey>,
    Backend: NStateBackend<ResourceKey, SetId>,
{
    if !authority
        .has_resource_admin_11(subject, resource_key)
        .map_err(NCrExecutionError::Authority)?
    {
        return Ok(NCrDecision::NotAuthorized);
    }

    let mut state = backend
        .load_state(resource_key)
        .map_err(NCrExecutionError::Load)?;
    let transition = match operation {
        NCrOperation::Commit => state.transition_commit_latest(policy),
        NCrOperation::Reject => state.transition_reject_pending(policy),
    }
    .map_err(NCrExecutionError::State)?;

    let NTransitionOutcome::Applied { reclaim_candidates } = transition else {
        return Ok(NCrDecision::NoPending);
    };

    backend
        .store_state(resource_key, &state)
        .map_err(NCrExecutionError::Store)?;
    Ok(NCrDecision::Applied { reclaim_candidates })
}
