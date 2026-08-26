use alloc::vec::Vec;

pub const MAX_PENDING_STATES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NFactor {
    N1,
    N2,
    N3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingMax(u8);

impl PendingMax {
    pub fn new(value: u8) -> Result<Self, NStateError> {
        if (1..=MAX_PENDING_STATES as u8).contains(&value) {
            Ok(Self(value))
        } else {
            Err(NStateError::InvalidPendingMax)
        }
    }

    pub fn get(self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NCrPolicy {
    pub factor: NFactor,
    pub pending_max: PendingMax,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NState<SetId> {
    committed: SetId,
    pending: Vec<SetId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NWriteAdmission {
    AcceptPending,
    CrRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NAppendOutcome {
    Appended,
    CrRequired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NTransitionOutcome<SetId> {
    NoPending,
    Applied { reclaim_candidates: Vec<SetId> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NStateError {
    InvalidPendingMax,
    StateCorrupt,
    AllocationFailure,
}

pub trait NStateBackend<ResourceKey, SetId> {
    type Error;

    fn load_state(&self, key: &ResourceKey) -> Result<NState<SetId>, Self::Error>;
    fn store_state(&mut self, key: &ResourceKey, state: &NState<SetId>) -> Result<(), Self::Error>;
}

impl<SetId> NState<SetId> {
    pub fn new(committed: SetId) -> Self {
        Self {
            committed,
            pending: Vec::new(),
        }
    }

    pub fn committed(&self) -> &SetId {
        &self.committed
    }

    pub fn pending(&self) -> &[SetId] {
        &self.pending
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn validate(&self, policy: NCrPolicy) -> Result<(), NStateError> {
        if self.pending.len() > MAX_PENDING_STATES || self.pending.len() > policy.pending_max.get()
        {
            return Err(NStateError::StateCorrupt);
        }
        Ok(())
    }

    pub fn write_admission(&self, policy: NCrPolicy) -> Result<NWriteAdmission, NStateError> {
        self.validate(policy)?;
        if self.pending.len() < policy.pending_max.get() {
            Ok(NWriteAdmission::AcceptPending)
        } else {
            Ok(NWriteAdmission::CrRequired)
        }
    }

    pub fn append_verified_pending(
        &mut self,
        candidate: SetId,
        policy: NCrPolicy,
    ) -> Result<NAppendOutcome, NStateError> {
        if self.write_admission(policy)? == NWriteAdmission::CrRequired {
            return Ok(NAppendOutcome::CrRequired);
        }

        self.pending
            .try_reserve(1)
            .map_err(|_| NStateError::AllocationFailure)?;
        self.pending.push(candidate);
        Ok(NAppendOutcome::Appended)
    }

    pub fn reserve_pending_slot(
        &mut self,
        policy: NCrPolicy,
    ) -> Result<NWriteAdmission, NStateError> {
        let admission = self.write_admission(policy)?;
        if admission == NWriteAdmission::CrRequired {
            return Ok(NWriteAdmission::CrRequired);
        }

        self.pending
            .try_reserve(1)
            .map_err(|_| NStateError::AllocationFailure)?;
        Ok(NWriteAdmission::AcceptPending)
    }

    pub fn validate_auto_commit_ready(&self) -> Result<(), NStateError> {
        if self.pending.is_empty() {
            Ok(())
        } else {
            Err(NStateError::StateCorrupt)
        }
    }

    pub fn transition_auto_commit_verified(
        &mut self,
        candidate: SetId,
    ) -> Result<SetId, NStateError> {
        self.validate_auto_commit_ready()?;
        Ok(core::mem::replace(&mut self.committed, candidate))
    }

    pub fn transition_commit_latest(
        &mut self,
        policy: NCrPolicy,
    ) -> Result<NTransitionOutcome<SetId>, NStateError> {
        self.validate(policy)?;
        if self.pending.is_empty() {
            return Ok(NTransitionOutcome::NoPending);
        }

        self.pending
            .try_reserve(1)
            .map_err(|_| NStateError::AllocationFailure)?;
        let latest = self.pending.pop().expect("pending was checked non-empty");
        let old_committed = core::mem::replace(&mut self.committed, latest);
        self.pending.push(old_committed);
        let reclaim_candidates = core::mem::take(&mut self.pending);

        Ok(NTransitionOutcome::Applied { reclaim_candidates })
    }

    pub fn transition_reject_pending(
        &mut self,
        policy: NCrPolicy,
    ) -> Result<NTransitionOutcome<SetId>, NStateError> {
        self.validate(policy)?;
        if self.pending.is_empty() {
            return Ok(NTransitionOutcome::NoPending);
        }

        let reclaim_candidates = core::mem::take(&mut self.pending);
        Ok(NTransitionOutcome::Applied { reclaim_candidates })
    }
}

#[cfg(test)]
mod tests {
    use super::{NCrPolicy, NFactor, NState, NStateError, NTransitionOutcome, PendingMax};

    fn policy(max: u8) -> NCrPolicy {
        NCrPolicy {
            factor: NFactor::N1,
            pending_max: PendingMax::new(max).unwrap(),
        }
    }

    #[test]
    fn validate_rejects_pending_above_policy_max() {
        let mut state = NState::new(0_u8);
        state.pending.try_reserve(2).unwrap();
        state.pending.push(1);
        state.pending.push(2);

        assert_eq!(state.validate(policy(1)), Err(NStateError::StateCorrupt));
    }

    #[test]
    fn validate_rejects_pending_above_global_max() {
        let mut state = NState::new(0_u8);
        state
            .pending
            .try_reserve(super::MAX_PENDING_STATES + 1)
            .unwrap();
        for value in 0..=super::MAX_PENDING_STATES {
            state.pending.push(value as u8);
        }

        assert_eq!(state.validate(policy(5)), Err(NStateError::StateCorrupt));
    }

    #[test]
    fn transitions_validate_before_attempting_to_repair_corrupt_state() {
        let mut state = NState::new(0_u8);
        state.pending.try_reserve(2).unwrap();
        state.pending.push(1);
        state.pending.push(2);
        let before = state.clone();

        assert_eq!(
            state.transition_commit_latest(policy(1)),
            Err(NStateError::StateCorrupt)
        );
        assert_eq!(state, before);
        assert_eq!(
            state.transition_reject_pending(policy(1)),
            Err(NStateError::StateCorrupt)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn transition_no_pending_does_not_change_state() {
        let mut state = NState::new(0_u8);

        assert_eq!(
            state.transition_commit_latest(policy(1)),
            Ok(NTransitionOutcome::NoPending)
        );
        assert_eq!(
            state.transition_reject_pending(policy(1)),
            Ok(NTransitionOutcome::NoPending)
        );
        assert_eq!(state, NState::new(0_u8));
    }

    #[test]
    fn auto_commit_transition_replaces_committed_and_returns_old() {
        let mut state = NState::new(100_u8);

        assert_eq!(state.transition_auto_commit_verified(200), Ok(100));
        assert_eq!(state.committed(), &200);
        assert!(state.pending().is_empty());
    }

    #[test]
    fn auto_commit_transition_rejects_nonempty_pending_without_mutation() {
        let mut state = NState::new(100_u8);
        state.pending.push(150);
        let before = state.clone();

        assert_eq!(
            state.transition_auto_commit_verified(200),
            Err(NStateError::StateCorrupt)
        );
        assert_eq!(state, before);
    }
}
