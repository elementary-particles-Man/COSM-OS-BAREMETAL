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
    DownstreamFailed,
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
}
