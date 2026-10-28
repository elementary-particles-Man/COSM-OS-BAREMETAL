use super::genesis_identity::DataId;
use super::n_control::{NError, NState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HumanOperationError {
    NotAuthorized,
    NoPending,
    PublicationFailed,
}

pub trait HumanAuthority {
    fn authorize(&self, operation: u8, data_id: DataId) -> bool;
}

pub struct HumanController<A: HumanAuthority> {
    pub authority: A,
}

impl<A: HumanAuthority> HumanController<A> {
    pub fn commit(&self, state: &mut NState, data_id: DataId) -> Result<(), HumanOperationError> {
        if !self.authority.authorize(1, data_id) {
            return Err(HumanOperationError::NotAuthorized);
        }
        state.commit().map_err(|e| match e {
            NError::NoPending => HumanOperationError::NoPending,
            NError::CrRequired => HumanOperationError::PublicationFailed,
        })
    }
    pub fn reject(&self, state: &mut NState, data_id: DataId) -> Result<(), HumanOperationError> {
        if !self.authority.authorize(2, data_id) {
            return Err(HumanOperationError::NotAuthorized);
        }
        state.reject().map_err(|_| HumanOperationError::NoPending)
    }

    pub fn commit_published<F>(
        &self,
        state: &mut NState,
        data_id: DataId,
        publish: F,
    ) -> Result<(), HumanOperationError>
    where
        F: FnOnce(&NState) -> Result<(), ()>,
    {
        if !self.authority.authorize(1, data_id) {
            return Err(HumanOperationError::NotAuthorized);
        }
        let mut candidate = *state;
        candidate
            .commit()
            .map_err(|_| HumanOperationError::NoPending)?;
        publish(&candidate).map_err(|_| HumanOperationError::PublicationFailed)?;
        *state = candidate;
        Ok(())
    }

    pub fn reject_published<F>(
        &self,
        state: &mut NState,
        data_id: DataId,
        publish: F,
    ) -> Result<(), HumanOperationError>
    where
        F: FnOnce(&NState) -> Result<(), ()>,
    {
        if !self.authority.authorize(2, data_id) {
            return Err(HumanOperationError::NotAuthorized);
        }
        let mut candidate = *state;
        candidate
            .reject()
            .map_err(|_| HumanOperationError::NoPending)?;
        publish(&candidate).map_err(|_| HumanOperationError::PublicationFailed)?;
        *state = candidate;
        Ok(())
    }
}
