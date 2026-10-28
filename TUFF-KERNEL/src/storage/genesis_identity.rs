#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FsUuid(pub [u8; 16]);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DataId(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjectIdentity {
    pub fs_uuid: FsUuid,
    pub data_id: DataId,
}
impl ObjectIdentity {
    pub const fn new(fs_uuid: FsUuid, data_id: DataId) -> Self {
        Self { fs_uuid, data_id }
    }
}
