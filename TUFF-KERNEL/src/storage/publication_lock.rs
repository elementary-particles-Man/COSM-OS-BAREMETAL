use super::genesis_identity::{DataId, FsUuid};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockError {
    WriterBusy,
    DataBusy,
    WrongOwner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicationLock {
    fs_uuid: Option<FsUuid>,
    data_id: Option<DataId>,
}

impl PublicationLock {
    pub const fn new() -> Self {
        Self {
            fs_uuid: None,
            data_id: None,
        }
    }
    pub fn acquire(&mut self, fs_uuid: FsUuid, data_id: DataId) -> Result<(), LockError> {
        if self.fs_uuid.is_some() {
            return Err(LockError::WriterBusy);
        }
        self.fs_uuid = Some(fs_uuid);
        self.data_id = Some(data_id);
        Ok(())
    }
    pub fn release(&mut self) {
        self.fs_uuid = None;
        self.data_id = None;
    }
    pub fn owns(&self, fs_uuid: FsUuid, data_id: DataId) -> bool {
        self.fs_uuid == Some(fs_uuid) && self.data_id == Some(data_id)
    }
}
