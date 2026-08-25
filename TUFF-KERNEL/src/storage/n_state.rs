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
}

#[cfg(test)]
mod tests {
    use super::{NCrPolicy, NFactor, NState, NStateError, PendingMax};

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
}
