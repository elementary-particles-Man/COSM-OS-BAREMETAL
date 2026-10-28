use super::cse_storage_bridge::{
    CseStorageError, CseStorageProvider, Storage4096PlainBlock, StorageEffectiveMkBindingV1,
};
use super::j_guard::{
    JClock, JDecision, JGuardError, JStateBackend, JWriteGuardPolicy, JWriteGuardState,
};
use super::n_control::{NError, NState};
use super::physical_rw_queue::PhysicalRwQueue;
use crate::security::s::{
    authorize_same_secid, ExecSec, InternalDecision, OperationClass, SecId, UserSec,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SjnError {
    Denied,
    J(JGuardError),
    JGuarded(u64),
    CrRequired,
    Cse(CseStorageError),
    Queue,
    Publication,
}

pub struct SjnWriteContext<'a, K, C, B, P> {
    pub user: &'a UserSec,
    pub exec: &'a ExecSec,
    pub object_secid: SecId,
    pub data_id: u64,
    pub binding: StorageEffectiveMkBindingV1,
    pub j_policy: &'a JWriteGuardPolicy,
    pub j_key: &'a K,
    pub clock: &'a C,
    pub j_backend: &'a mut B,
    pub cse: &'a mut P,
}

pub fn execute_write<K, C, B, P, Publish>(
    context: SjnWriteContext<'_, K, C, B, P>,
    plain: Storage4096PlainBlock,
    queue: &mut PhysicalRwQueue,
    _request_id: u64,
    n_state: &mut NState,
    dispatch: impl FnOnce(
        &mut PhysicalRwQueue,
        super::cse_storage_bridge::Storage4096EncodedBlock,
    ) -> Result<(), ()>,
    publish: Publish,
) -> Result<(), SjnError>
where
    C: JClock,
    B: JStateBackend<K>,
    P: CseStorageProvider,
    Publish: FnOnce(&NState) -> Result<(), ()>,
{
    if authorize_same_secid(
        OperationClass::Write,
        context.user,
        context.exec,
        context.object_secid,
    ) != InternalDecision::Allow
    {
        return Err(SjnError::Denied);
    }
    let old_n = *n_state;
    let mut candidate_n = old_n;
    candidate_n
        .add_pending(super::genesis_identity::DataId(context.data_id))
        .map_err(|e| match e {
            NError::CrRequired => SjnError::CrRequired,
            NError::NoPending => SjnError::CrRequired,
        })?;
    let j_state = context
        .j_backend
        .load_state(context.j_key)
        .map_err(SjnError::J)?;
    let now = context.clock.now_seconds().map_err(SjnError::J)?;
    match context
        .j_policy
        .evaluate_guard(now, &j_state)
        .map_err(SjnError::J)?
    {
        JDecision::Allow => {}
        JDecision::Guarded { remaining_seconds } => {
            return Err(SjnError::JGuarded(remaining_seconds))
        }
    }
    let encoded = context
        .cse
        .encode_storage4096(plain, context.binding)
        .map_err(SjnError::Cse)?;
    dispatch(queue, encoded).map_err(|_| SjnError::Queue)?;
    publish(&candidate_n).map_err(|_| SjnError::Publication)?;
    context
        .j_backend
        .store_state(
            context.j_key,
            JWriteGuardState {
                last_mutation_stamp: Some(now),
            },
        )
        .map_err(SjnError::J)?;
    *n_state = candidate_n;
    Ok(())
}
