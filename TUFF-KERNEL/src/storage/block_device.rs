pub use crate::storage::physical_rw_queue::{BlockIoDevice, PhysicalIoError};

#[derive(Debug, PartialEq, Eq)]
pub enum BlockDeviceRole {
    BootArtifactSource,
    FutureSwapLikeBacking,
    FutureReadOnlyStore,
    ProvisionalPlaceholder,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BlockDeviceBoundary {
    pub role: BlockDeviceRole,
    pub heap_required: bool,
}

impl BlockDeviceBoundary {
    pub const fn boot_artifact_source() -> Self {
        Self {
            role: BlockDeviceRole::BootArtifactSource,
            heap_required: false,
        }
    }

    pub const fn placeholder() -> Self {
        Self {
            role: BlockDeviceRole::ProvisionalPlaceholder,
            heap_required: false,
        }
    }
}
