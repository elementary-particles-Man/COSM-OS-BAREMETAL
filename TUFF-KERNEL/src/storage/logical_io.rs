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

pub struct LogicalIoBoundary;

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
}
