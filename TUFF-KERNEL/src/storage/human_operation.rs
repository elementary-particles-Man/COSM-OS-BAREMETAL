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
}
