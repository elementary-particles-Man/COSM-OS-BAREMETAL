use crate::security::s::{
    authorize_cross_secid, authorize_same_secid, CrossOperationClass, EnforcementWrapper, ExecSec,
    InternalDecision, OperationClass, SecId, UserSec,
};
use crate::storage::folder_policy::{FolderMutationPolicy, PolicyTransformError};
use crate::storage::physical_rw_queue::{PhysicalRwQueue, PhysicalRwRequest};
use alloc::vec::Vec;

pub struct LogicalIoSecurityContext<'a> {
    pub user: &'a UserSec,
    pub exec: &'a ExecSec,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LogicalOutcome<T> {
    Forwarded(T),
    SuppressedNoMutation,
    Invisible,
    DenyNoData,
}

impl<T> From<Result<T, InternalDecision>> for LogicalOutcome<T> {
    fn from(res: Result<T, InternalDecision>) -> Self {
        match res {
            Ok(v) => LogicalOutcome::Forwarded(v),
            Err(InternalDecision::SuppressNoMutation) => LogicalOutcome::SuppressedNoMutation,
            Err(InternalDecision::Invisible) => LogicalOutcome::Invisible,
            Err(InternalDecision::DenyNoData) => LogicalOutcome::DenyNoData,
            Err(InternalDecision::Allow) => unreachable!(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PipelineError {
    ReadCurrentFailed,
    TransformError(PolicyTransformError),
    JGuardError(crate::storage::j_guard::JGuardError),
    JGuarded(u64),
    DownstreamFailed,
    JStoreFailed(crate::storage::j_guard::JGuardError),
}

#[derive(Debug, PartialEq, Eq)]
pub enum JNWritePipelineError<SetId, NBackendError> {
    ReadCurrentFailed,
    TransformError(PolicyTransformError),
    JGuardError(crate::storage::j_guard::JGuardError),
    JGuarded(u64),
    NLoadFailed(NBackendError),
    NStateError(crate::storage::n_state::NStateError),
    NCrRequired,
    DownstreamFailed,
    NStoreFailed {
        error: NBackendError,
        candidate: SetId,
    },
    JStoreFailedAfterNRegistered(crate::storage::j_guard::JGuardError),
}

#[derive(Debug, PartialEq, Eq)]
pub enum JNAutoCommitWriteSuccess<SetId> {
    Committed { reclaim_old: SetId },
}

#[derive(Debug, PartialEq, Eq)]
pub enum JNAutoCommitPipelineError<SetId, NBackendError> {
    ReadCurrentFailed,
    TransformError(PolicyTransformError),
    JGuardError(crate::storage::j_guard::JGuardError),
    JGuarded(u64),
    NLoadFailed(NBackendError),
    NStateError(crate::storage::n_state::NStateError),
    DownstreamFailed,
    NStoreFailed {
        error: NBackendError,
        candidate: SetId,
    },
    JStoreFailedAfterNAutoCommit {
        error: crate::storage::j_guard::JGuardError,
        retained_old: SetId,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum NModeWriteSuccess<SetId> {
    HumanPendingRegistered,
    AutoCommitted { reclaim_old: SetId },
}

#[derive(Debug, PartialEq, Eq)]
pub enum NModeWritePipelineError<SetId, NBackendError> {
    HumanCr(JNWritePipelineError<SetId, NBackendError>),
    AutoCommit(JNAutoCommitPipelineError<SetId, NBackendError>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecoveryMarkerStatus<CatalogError, RecoveryId> {
    Retired,
    Deferred {
        error: CatalogError,
        recovery_id: RecoveryId,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub enum UnreferencedCandidateCleanup<CatalogError, ReclaimError, SetId, RecoveryId> {
    Abandoned,
    RecoveryPending(
        crate::storage::verified_candidate::CandidateAbandonError<
            CatalogError,
            ReclaimError,
            SetId,
            RecoveryId,
        >,
    ),
}
#[derive(Debug, PartialEq, Eq)]
pub enum PublishedNModeState<SetId> {
    HumanPendingRegistered,
    AutoCommitted { retained_old: SetId },
}
#[derive(Debug, PartialEq, Eq)]
pub enum PublicationIntentStatus<JournalError, TxnId> {
    Retired,
    Deferred { error: JournalError, txn_id: TxnId },
}
#[derive(Debug, PartialEq, Eq)]
pub enum VerifiedNModeWriteSuccess<TxnId, SetId, CatalogError, RecoveryId, JournalError> {
    HumanPendingRegistered {
        recovery: RecoveryMarkerStatus<CatalogError, RecoveryId>,
        publication: PublicationIntentStatus<JournalError, TxnId>,
    },
    AutoCommitted {
        reclaim: crate::storage::n_j_publication::AutoCommitReclaimTicket<TxnId, SetId>,
        recovery: RecoveryMarkerStatus<CatalogError, RecoveryId>,
    },
}
#[derive(Debug, PartialEq, Eq)]
pub enum VerifiedNModeWritePipelineError<
    TxnId,
    SetId,
    RecoveryId,
    ProducerError,
    NBackendError,
    CatalogError,
    ReclaimError,
    JournalError,
> {
    ReadCurrentFailed,
    TransformError(PolicyTransformError),
    JGuardError(crate::storage::j_guard::JGuardError),
    JGuarded(u64),
    NLoadFailed(NBackendError),
    NStateError(crate::storage::n_state::NStateError),
    NCrRequired,
    ProducerFailed(ProducerError),
    PublicationBarrierLoadFailed(JournalError),
    PublicationRecoveryRequired,
    PublicationPersistFailed {
        error: JournalError,
        cleanup: UnreferencedCandidateCleanup<CatalogError, ReclaimError, SetId, RecoveryId>,
    },
    CandidateStateFailed {
        error: crate::storage::n_state::NStateError,
        cleanup: UnreferencedCandidateCleanup<CatalogError, ReclaimError, SetId, RecoveryId>,
    },
    NStoreFailed {
        error: NBackendError,
        cleanup: UnreferencedCandidateCleanup<CatalogError, ReclaimError, SetId, RecoveryId>,
    },
    JStoreFailedAfterNPublished {
        error: crate::storage::j_guard::JGuardError,
        recovery_id: RecoveryId,
        published: PublishedNModeState<SetId>,
        publication_txn_id: TxnId,
    },
}

pub struct LogicalIoBoundary;

fn cleanup_candidate<SetId, RecoveryId, Catalog, Reclaimer>(
    catalog: &mut Catalog,
    reclaimer: &mut Reclaimer,
    candidate: crate::storage::verified_candidate::VerifiedCandidate<SetId, RecoveryId>,
) -> UnreferencedCandidateCleanup<Catalog::Error, Reclaimer::Error, SetId, RecoveryId>
where
    Catalog: crate::storage::verified_candidate::CandidateRecoveryCatalog<SetId, RecoveryId>,
    Reclaimer: crate::storage::verified_candidate::CandidateReclaimer<SetId, RecoveryId>,
{
    match crate::storage::verified_candidate::abandon_unreferenced_candidate(
        catalog, reclaimer, candidate,
    ) {
        Ok(()) => UnreferencedCandidateCleanup::Abandoned,
        Err(e) => UnreferencedCandidateCleanup::RecoveryPending(e),
    }
}

fn finalize_candidate<SetId, RecoveryId, Catalog>(
    catalog: &mut Catalog,
    candidate: crate::storage::verified_candidate::VerifiedCandidate<SetId, RecoveryId>,
) -> RecoveryMarkerStatus<Catalog::Error, RecoveryId>
where
    Catalog: crate::storage::verified_candidate::CandidateRecoveryCatalog<SetId, RecoveryId>,
{
    match crate::storage::verified_candidate::finalize_referenced_candidate(catalog, candidate) {
        Ok(()) => RecoveryMarkerStatus::Retired,
        Err(crate::storage::verified_candidate::CandidateFinalizeError::Retire {
            error,
            candidate,
        }) => {
            let (_, id) = candidate.into_parts();
            RecoveryMarkerStatus::Deferred {
                error,
                recovery_id: id,
            }
        }
    }
}

impl LogicalIoBoundary {
    pub fn authorize_same<F, R>(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        op: OperationClass,
        callback: F,
    ) -> LogicalOutcome<R>
    where
        F: FnOnce() -> R,
    {
        let decision = authorize_same_secid(op, ctx.user, ctx.exec, resource_secid);
        EnforcementWrapper::execute(decision, callback).into()
    }

    pub fn authorize_cross<F, R>(
        ctx: &LogicalIoSecurityContext,
        source_secid: SecId,
        dest_secid: SecId,
        op: CrossOperationClass,
        callback: F,
    ) -> LogicalOutcome<R>
    where
        F: FnOnce() -> R,
    {
        let decision = authorize_cross_secid(op, ctx.user, ctx.exec, source_secid, dest_secid);
        EnforcementWrapper::execute(decision, callback).into()
    }

    fn apply_policy_stage<ReadFn>(
        policy: FolderMutationPolicy,
        incoming: &[u8],
        read_current: ReadFn,
    ) -> Result<Vec<u8>, PipelineError>
    where
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
    {
        let existing = if policy == FolderMutationPolicy::AppendOnly {
            match read_current() {
                Ok(data) => data,
                Err(_) => return Err(PipelineError::ReadCurrentFailed),
            }
        } else {
            None
        };

        policy
            .transform_payload(incoming, existing.as_deref())
            .map_err(PipelineError::TransformError)
    }

    pub fn execute_policy_secured_write<ReadFn, WriteFn>(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        policy: FolderMutationPolicy,
        incoming: &[u8],
        read_current: ReadFn,
        write_downstream: WriteFn,
    ) -> LogicalOutcome<Result<(), PipelineError>>
    where
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
        WriteFn: FnOnce(Vec<u8>) -> Result<(), ()>,
    {
        Self::authorize_same(ctx, resource_secid, OperationClass::Write, || {
            let transformed = Self::apply_policy_stage(policy, incoming, read_current)?;
            write_downstream(transformed).map_err(|_| PipelineError::DownstreamFailed)
        })
    }

    pub fn enqueue_secured_write(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        request: PhysicalRwRequest,
        queue: &mut PhysicalRwQueue,
    ) -> LogicalOutcome<Result<(), &'static str>> {
        Self::authorize_same(ctx, resource_secid, OperationClass::Write, || {
            queue.enqueue(request)
        })
    }

    pub fn enqueue_policy_secured_write<ReadFn>(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        policy: FolderMutationPolicy,
        mut request: PhysicalRwRequest,
        queue: &mut PhysicalRwQueue,
        read_current: ReadFn,
    ) -> LogicalOutcome<Result<(), PipelineError>>
    where
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
    {
        Self::authorize_same(ctx, resource_secid, OperationClass::Write, || {
            let incoming = core::mem::take(&mut request.payload);
            let transformed = Self::apply_policy_stage(policy, &incoming, read_current)?;
            request.payload = transformed;
            queue
                .enqueue(request)
                .map_err(|_| PipelineError::DownstreamFailed)
        })
    }

    pub fn execute_j_secured_write<K, ReadFn, WriteFn, Clock, Backend>(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        policy: FolderMutationPolicy,
        j_policy: &crate::storage::j_guard::JWriteGuardPolicy,
        j_key: &K,
        clock: &Clock,
        backend: &mut Backend,
        incoming: &[u8],
        read_current: ReadFn,
        write_downstream: WriteFn,
    ) -> LogicalOutcome<Result<(), PipelineError>>
    where
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
        WriteFn: FnOnce(Vec<u8>) -> Result<(), ()>,
        Clock: crate::storage::j_guard::JClock,
        Backend: crate::storage::j_guard::JStateBackend<K>,
    {
        Self::authorize_same(ctx, resource_secid, OperationClass::Write, || {
            let transformed = Self::apply_policy_stage(policy, incoming, read_current)?;

            let state = backend
                .load_state(j_key)
                .map_err(PipelineError::JGuardError)?;
            let current_time = clock.now_seconds().map_err(PipelineError::JGuardError)?;

            match j_policy.evaluate_guard(current_time, &state) {
                Ok(crate::storage::j_guard::JDecision::Allow) => {}
                Ok(crate::storage::j_guard::JDecision::Guarded { remaining_seconds }) => {
                    return Err(PipelineError::JGuarded(remaining_seconds));
                }
                Err(e) => return Err(PipelineError::JGuardError(e)),
            }

            write_downstream(transformed).map_err(|_| PipelineError::DownstreamFailed)?;

            let new_state = crate::storage::j_guard::JWriteGuardState {
                last_mutation_stamp: Some(current_time),
            };
            backend
                .store_state(j_key, new_state)
                .map_err(PipelineError::JStoreFailed)?;

            Ok(())
        })
    }

    pub fn execute_j_n_secured_write<
        JKey,
        NKey,
        SetId,
        ReadFn,
        WriteFn,
        Clock,
        JBackend,
        NBackend,
        NBackendError,
    >(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        folder_policy: FolderMutationPolicy,
        j_policy: &crate::storage::j_guard::JWriteGuardPolicy,
        j_key: &JKey,
        n_policy: crate::storage::n_state::NCrPolicy,
        n_key: &NKey,
        clock: &Clock,
        j_backend: &mut JBackend,
        n_backend: &mut NBackend,
        incoming: &[u8],
        read_current: ReadFn,
        write_verified_candidate: WriteFn,
    ) -> LogicalOutcome<Result<(), JNWritePipelineError<SetId, NBackendError>>>
    where
        SetId: Clone,
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
        WriteFn: FnOnce(Vec<u8>) -> Result<SetId, ()>,
        Clock: crate::storage::j_guard::JClock,
        JBackend: crate::storage::j_guard::JStateBackend<JKey>,
        NBackend: crate::storage::n_state::NStateBackend<NKey, SetId, Error = NBackendError>,
    {
        Self::authorize_same(ctx, resource_secid, OperationClass::Write, || {
            let transformed = Self::apply_policy_stage(folder_policy, incoming, read_current)
                .map_err(|error| match error {
                    PipelineError::ReadCurrentFailed => JNWritePipelineError::ReadCurrentFailed,
                    PipelineError::TransformError(error) => {
                        JNWritePipelineError::TransformError(error)
                    }
                    _ => unreachable!(),
                })?;

            let j_state = j_backend
                .load_state(j_key)
                .map_err(JNWritePipelineError::JGuardError)?;
            let current_time = clock
                .now_seconds()
                .map_err(JNWritePipelineError::JGuardError)?;
            match j_policy.evaluate_guard(current_time, &j_state) {
                Ok(crate::storage::j_guard::JDecision::Allow) => {}
                Ok(crate::storage::j_guard::JDecision::Guarded { remaining_seconds }) => {
                    return Err(JNWritePipelineError::JGuarded(remaining_seconds));
                }
                Err(error) => return Err(JNWritePipelineError::JGuardError(error)),
            }

            let mut n_state = n_backend
                .load_state(n_key)
                .map_err(JNWritePipelineError::NLoadFailed)?;
            match n_state
                .reserve_pending_slot(n_policy)
                .map_err(JNWritePipelineError::NStateError)?
            {
                crate::storage::n_state::NWriteAdmission::AcceptPending => {}
                crate::storage::n_state::NWriteAdmission::CrRequired => {
                    return Err(JNWritePipelineError::NCrRequired);
                }
            }

            let candidate = write_verified_candidate(transformed)
                .map_err(|_| JNWritePipelineError::DownstreamFailed)?;
            let candidate_on_store_failure = candidate.clone();
            match n_state.append_verified_pending(candidate, n_policy) {
                Ok(crate::storage::n_state::NAppendOutcome::Appended) => {}
                Ok(crate::storage::n_state::NAppendOutcome::CrRequired) => {
                    return Err(JNWritePipelineError::NStateError(
                        crate::storage::n_state::NStateError::StateCorrupt,
                    ));
                }
                Err(error) => return Err(JNWritePipelineError::NStateError(error)),
            }

            n_backend.store_state(n_key, &n_state).map_err(|error| {
                JNWritePipelineError::NStoreFailed {
                    error,
                    candidate: candidate_on_store_failure,
                }
            })?;

            let new_j_state = crate::storage::j_guard::JWriteGuardState {
                last_mutation_stamp: Some(current_time),
            };
            j_backend
                .store_state(j_key, new_j_state)
                .map_err(JNWritePipelineError::JStoreFailedAfterNRegistered)?;

            Ok(())
        })
    }

    pub fn execute_j_n_auto_commit_secured_write<
        JKey,
        NKey,
        SetId,
        ReadFn,
        WriteFn,
        Clock,
        JBackend,
        NBackend,
        NBackendError,
    >(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        folder_policy: FolderMutationPolicy,
        j_policy: &crate::storage::j_guard::JWriteGuardPolicy,
        j_key: &JKey,
        n_policy: crate::storage::n_auto_commit::NAutoCommitPolicy,
        n_key: &NKey,
        clock: &Clock,
        j_backend: &mut JBackend,
        n_backend: &mut NBackend,
        incoming: &[u8],
        read_current: ReadFn,
        write_verified_candidate: WriteFn,
    ) -> LogicalOutcome<
        Result<JNAutoCommitWriteSuccess<SetId>, JNAutoCommitPipelineError<SetId, NBackendError>>,
    >
    where
        SetId: Clone,
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
        WriteFn: FnOnce(Vec<u8>) -> Result<SetId, ()>,
        Clock: crate::storage::j_guard::JClock,
        JBackend: crate::storage::j_guard::JStateBackend<JKey>,
        NBackend: crate::storage::n_state::NStateBackend<NKey, SetId, Error = NBackendError>,
    {
        Self::authorize_same(ctx, resource_secid, OperationClass::Write, || {
            let transformed = Self::apply_policy_stage(folder_policy, incoming, read_current)
                .map_err(|error| match error {
                    PipelineError::ReadCurrentFailed => {
                        JNAutoCommitPipelineError::ReadCurrentFailed
                    }
                    PipelineError::TransformError(error) => {
                        JNAutoCommitPipelineError::TransformError(error)
                    }
                    _ => unreachable!(),
                })?;

            let j_state = j_backend
                .load_state(j_key)
                .map_err(JNAutoCommitPipelineError::JGuardError)?;
            let current_time = clock
                .now_seconds()
                .map_err(JNAutoCommitPipelineError::JGuardError)?;
            match j_policy.evaluate_guard(current_time, &j_state) {
                Ok(crate::storage::j_guard::JDecision::Allow) => {}
                Ok(crate::storage::j_guard::JDecision::Guarded { remaining_seconds }) => {
                    return Err(JNAutoCommitPipelineError::JGuarded(remaining_seconds));
                }
                Err(error) => return Err(JNAutoCommitPipelineError::JGuardError(error)),
            }

            let result = crate::storage::n_auto_commit::execute_verified_auto_commit(
                n_key,
                n_policy,
                n_backend,
                |_: crate::storage::n_auto_commit::NAutoCommitPolicy| {
                    write_verified_candidate(transformed).map_err(|_| ())
                },
            );
            let reclaim_old = match result {
                Ok(crate::storage::n_auto_commit::NAutoCommitDecision::Committed {
                    reclaim_old,
                }) => reclaim_old,
                Err(crate::storage::n_auto_commit::NAutoCommitExecutionError::Load(error)) => {
                    return Err(JNAutoCommitPipelineError::NLoadFailed(error));
                }
                Err(crate::storage::n_auto_commit::NAutoCommitExecutionError::State(error)) => {
                    return Err(JNAutoCommitPipelineError::NStateError(error));
                }
                Err(crate::storage::n_auto_commit::NAutoCommitExecutionError::Prepare(())) => {
                    return Err(JNAutoCommitPipelineError::DownstreamFailed);
                }
                Err(crate::storage::n_auto_commit::NAutoCommitExecutionError::Store {
                    error,
                    candidate,
                }) => {
                    return Err(JNAutoCommitPipelineError::NStoreFailed { error, candidate });
                }
            };

            let new_j_state = crate::storage::j_guard::JWriteGuardState {
                last_mutation_stamp: Some(current_time),
            };
            j_backend.store_state(j_key, new_j_state).map_err(|error| {
                JNAutoCommitPipelineError::JStoreFailedAfterNAutoCommit {
                    error,
                    retained_old: reclaim_old.clone(),
                }
            })?;

            Ok(JNAutoCommitWriteSuccess::Committed { reclaim_old })
        })
    }

    pub fn execute_j_n_mode_secured_write<
        JKey,
        NKey,
        SetId,
        ReadFn,
        WriteFn,
        Clock,
        JBackend,
        NBackend,
        NBackendError,
    >(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        folder_policy: FolderMutationPolicy,
        j_policy: &crate::storage::j_guard::JWriteGuardPolicy,
        j_key: &JKey,
        n_mode: crate::storage::n_mode::NModePolicy,
        n_key: &NKey,
        clock: &Clock,
        j_backend: &mut JBackend,
        n_backend: &mut NBackend,
        incoming: &[u8],
        read_current: ReadFn,
        write_verified_candidate: WriteFn,
    ) -> LogicalOutcome<
        Result<NModeWriteSuccess<SetId>, NModeWritePipelineError<SetId, NBackendError>>,
    >
    where
        SetId: Clone,
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
        WriteFn: FnOnce(Vec<u8>) -> Result<SetId, ()>,
        Clock: crate::storage::j_guard::JClock,
        JBackend: crate::storage::j_guard::JStateBackend<JKey>,
        NBackend: crate::storage::n_state::NStateBackend<NKey, SetId, Error = NBackendError>,
    {
        match n_mode {
            crate::storage::n_mode::NModePolicy::HumanCr(policy) => {
                match Self::execute_j_n_secured_write(
                    ctx,
                    resource_secid,
                    folder_policy,
                    j_policy,
                    j_key,
                    policy,
                    n_key,
                    clock,
                    j_backend,
                    n_backend,
                    incoming,
                    read_current,
                    write_verified_candidate,
                ) {
                    LogicalOutcome::Forwarded(Ok(())) => {
                        LogicalOutcome::Forwarded(Ok(NModeWriteSuccess::HumanPendingRegistered))
                    }
                    LogicalOutcome::Forwarded(Err(error)) => {
                        LogicalOutcome::Forwarded(Err(NModeWritePipelineError::HumanCr(error)))
                    }
                    LogicalOutcome::SuppressedNoMutation => LogicalOutcome::SuppressedNoMutation,
                    LogicalOutcome::Invisible => LogicalOutcome::Invisible,
                    LogicalOutcome::DenyNoData => LogicalOutcome::DenyNoData,
                }
            }
            crate::storage::n_mode::NModePolicy::AutoCommit(policy) => {
                match Self::execute_j_n_auto_commit_secured_write(
                    ctx,
                    resource_secid,
                    folder_policy,
                    j_policy,
                    j_key,
                    policy,
                    n_key,
                    clock,
                    j_backend,
                    n_backend,
                    incoming,
                    read_current,
                    write_verified_candidate,
                ) {
                    LogicalOutcome::Forwarded(Ok(JNAutoCommitWriteSuccess::Committed {
                        reclaim_old,
                    })) => LogicalOutcome::Forwarded(Ok(NModeWriteSuccess::AutoCommitted {
                        reclaim_old,
                    })),
                    LogicalOutcome::Forwarded(Err(error)) => {
                        LogicalOutcome::Forwarded(Err(NModeWritePipelineError::AutoCommit(error)))
                    }
                    LogicalOutcome::SuppressedNoMutation => LogicalOutcome::SuppressedNoMutation,
                    LogicalOutcome::Invisible => LogicalOutcome::Invisible,
                    LogicalOutcome::DenyNoData => LogicalOutcome::DenyNoData,
                }
            }
        }
    }

    pub fn execute_j_n_mode_verified_secured_write<
        TxnId,
        JKey,
        NKey,
        SetId,
        RecoveryId,
        ReadFn,
        Clock,
        JBackend,
        NBackend,
        NBackendError,
        Producer,
        Catalog,
        Reclaimer,
        Journal,
    >(
        ctx: &LogicalIoSecurityContext,
        resource_secid: SecId,
        folder_policy: FolderMutationPolicy,
        j_policy: &crate::storage::j_guard::JWriteGuardPolicy,
        j_key: &JKey,
        n_mode: crate::storage::n_mode::NModePolicy,
        n_key: &NKey,
        clock: &Clock,
        j_backend: &mut JBackend,
        n_backend: &mut NBackend,
        txn_id: TxnId,
        journal: &mut Journal,
        producer: &mut Producer,
        catalog: &mut Catalog,
        reclaimer: &mut Reclaimer,
        incoming: &[u8],
        read_current: ReadFn,
    ) -> LogicalOutcome<
        Result<
            VerifiedNModeWriteSuccess<TxnId, SetId, Catalog::Error, RecoveryId, Journal::Error>,
            VerifiedNModeWritePipelineError<
                TxnId,
                SetId,
                RecoveryId,
                Producer::Error,
                NBackendError,
                Catalog::Error,
                Reclaimer::Error,
                Journal::Error,
            >,
        >,
    >
    where
        SetId: Clone,
        ReadFn: FnOnce() -> Result<Option<Vec<u8>>, ()>,
        Clock: crate::storage::j_guard::JClock,
        JBackend: crate::storage::j_guard::JStateBackend<JKey>,
        NBackend: crate::storage::n_state::NStateBackend<NKey, SetId, Error = NBackendError>,
        Journal: crate::storage::n_j_publication::NJPublicationJournal<TxnId, NKey, JKey, SetId>,
        TxnId: Clone,
        JKey: Clone,
        NKey: Clone,
        NKey: PartialEq,
        JKey: PartialEq,
        Producer: crate::storage::verified_candidate::VerifiedCandidateProducer<
            Vec<u8>,
            SetId,
            RecoveryId,
        >,
        Catalog: crate::storage::verified_candidate::CandidateRecoveryCatalog<SetId, RecoveryId>,
        Reclaimer: crate::storage::verified_candidate::CandidateReclaimer<SetId, RecoveryId>,
    {
        Self::authorize_same(ctx, resource_secid, OperationClass::Write, || {
            match journal.has_outstanding_for_resource(n_key, j_key) {
                Ok(false) => {}
                Ok(true) => {
                    return Err(VerifiedNModeWritePipelineError::PublicationRecoveryRequired)
                }
                Err(error) => {
                    return Err(
                        VerifiedNModeWritePipelineError::PublicationBarrierLoadFailed(error),
                    )
                }
            }
            let transformed = match Self::apply_policy_stage(folder_policy, incoming, read_current)
            {
                Ok(v) => v,
                Err(PipelineError::ReadCurrentFailed) => {
                    return Err(VerifiedNModeWritePipelineError::ReadCurrentFailed)
                }
                Err(PipelineError::TransformError(e)) => {
                    return Err(VerifiedNModeWritePipelineError::TransformError(e))
                }
                Err(_) => unreachable!(),
            };
            let js = j_backend
                .load_state(j_key)
                .map_err(VerifiedNModeWritePipelineError::JGuardError)?;
            let now = clock
                .now_seconds()
                .map_err(VerifiedNModeWritePipelineError::JGuardError)?;
            match j_policy
                .evaluate_guard(now, &js)
                .map_err(VerifiedNModeWritePipelineError::JGuardError)?
            {
                crate::storage::j_guard::JDecision::Guarded {
                    remaining_seconds: r,
                } => return Err(VerifiedNModeWritePipelineError::JGuarded(r)),
                crate::storage::j_guard::JDecision::Allow => {}
            }
            let (state, candidate, published) = match n_mode {
                crate::storage::n_mode::NModePolicy::HumanCr(policy) => {
                    let mut s = n_backend
                        .load_state(n_key)
                        .map_err(VerifiedNModeWritePipelineError::NLoadFailed)?;
                    match s
                        .reserve_pending_slot(policy)
                        .map_err(VerifiedNModeWritePipelineError::NStateError)?
                    {
                        crate::storage::n_state::NWriteAdmission::CrRequired => {
                            return Err(VerifiedNModeWritePipelineError::NCrRequired)
                        }
                        crate::storage::n_state::NWriteAdmission::AcceptPending => {}
                    }
                    let c = producer
                        .prepare_verified_candidate(transformed, policy.factor)
                        .map_err(VerifiedNModeWritePipelineError::ProducerFailed)?;
                    let id = c.set_id().clone();
                    match s.append_verified_pending(id, policy) {
                        Ok(crate::storage::n_state::NAppendOutcome::Appended) => {}
                        Ok(crate::storage::n_state::NAppendOutcome::CrRequired) => {
                            let cl = cleanup_candidate(catalog, reclaimer, c);
                            return Err(VerifiedNModeWritePipelineError::CandidateStateFailed {
                                error: crate::storage::n_state::NStateError::StateCorrupt,
                                cleanup: cl,
                            });
                        }
                        Err(e) => {
                            let cl = cleanup_candidate(catalog, reclaimer, c);
                            return Err(VerifiedNModeWritePipelineError::CandidateStateFailed {
                                error: e,
                                cleanup: cl,
                            });
                        }
                    }
                    (s, c, PublishedNModeState::HumanPendingRegistered)
                }
                crate::storage::n_mode::NModePolicy::AutoCommit(policy) => {
                    let mut s = n_backend
                        .load_state(n_key)
                        .map_err(VerifiedNModeWritePipelineError::NLoadFailed)?;
                    s.validate_auto_commit_ready()
                        .map_err(VerifiedNModeWritePipelineError::NStateError)?;
                    let c = producer
                        .prepare_verified_candidate(transformed, policy.factor)
                        .map_err(VerifiedNModeWritePipelineError::ProducerFailed)?;
                    let id = c.set_id().clone();
                    let old = match s.transition_auto_commit_verified(id) {
                        Ok(old) => old,
                        Err(e) => {
                            let cl = cleanup_candidate(catalog, reclaimer, c);
                            return Err(VerifiedNModeWritePipelineError::CandidateStateFailed {
                                error: e,
                                cleanup: cl,
                            });
                        }
                    };
                    (
                        s,
                        c,
                        PublishedNModeState::AutoCommitted { retained_old: old },
                    )
                }
            };
            let candidate_id = candidate.set_id().clone();
            let publication = match &published {
                PublishedNModeState::HumanPendingRegistered => {
                    crate::storage::n_j_publication::NPublicationKind::HumanPending {
                        candidate: candidate_id,
                    }
                }
                PublishedNModeState::AutoCommitted { retained_old } => {
                    crate::storage::n_j_publication::NPublicationKind::AutoCommitted {
                        candidate: candidate_id,
                        retained_old: retained_old.clone(),
                    }
                }
            };
            let record = crate::storage::n_j_publication::NJPublicationRecord::new_prepared(
                txn_id,
                (*n_key).clone(),
                (*j_key).clone(),
                publication,
                now,
            );
            let prepared = match crate::storage::n_j_publication::persist_n_j_publication_intent(
                journal, record,
            ) {
                Ok(prepared) => prepared,
                Err(crate::storage::n_j_publication::PrepareNJPublicationError::Persist {
                    error,
                    ..
                }) => {
                    let cleanup = cleanup_candidate(catalog, reclaimer, candidate);
                    return Err(VerifiedNModeWritePipelineError::PublicationPersistFailed {
                        error,
                        cleanup,
                    });
                }
            };
            if let Err(error) = n_backend.store_state(n_key, &state) {
                let cl = cleanup_candidate(catalog, reclaimer, candidate);
                return Err(VerifiedNModeWritePipelineError::NStoreFailed { error, cleanup: cl });
            }
            let old = match &published {
                PublishedNModeState::AutoCommitted { retained_old } => Some(retained_old.clone()),
                _ => None,
            };
            if let Err(error) = j_backend.store_state(
                j_key,
                crate::storage::j_guard::JWriteGuardState {
                    last_mutation_stamp: Some(now),
                },
            ) {
                let (_, rid) = candidate.into_parts();
                return Err(
                    VerifiedNModeWritePipelineError::JStoreFailedAfterNPublished {
                        error,
                        recovery_id: rid,
                        published,
                        publication_txn_id: prepared.record().txn_id().clone(),
                    },
                );
            }
            let recovery = finalize_candidate(catalog, candidate);
            match old {
                Some(old) => Ok(VerifiedNModeWriteSuccess::AutoCommitted {
                    reclaim: prepared.into_auto_commit_reclaim_ticket(old),
                    recovery,
                }),
                None => {
                    let publication = match journal.retire(prepared.record().txn_id()) {
                        Ok(()) => PublicationIntentStatus::Retired,
                        Err(error) => PublicationIntentStatus::Deferred {
                            error,
                            txn_id: prepared.record().txn_id().clone(),
                        },
                    };
                    Ok(VerifiedNModeWriteSuccess::HumanPendingRegistered {
                        recovery,
                        publication,
                    })
                }
            }
        })
    }
}
