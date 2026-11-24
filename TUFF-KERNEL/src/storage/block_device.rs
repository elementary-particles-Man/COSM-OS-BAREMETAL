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

pub fn validate_range(
    block_size: u64,
    block_count: u64,
    lba: u64,
    byte_len: usize,
) -> Result<(), &'static str> {
    if block_size == 0 {
        return Err("invalid block size");
    }
    let blocks_needed = ((byte_len as u64) + block_size - 1) / block_size;
    let end_lba = lba.checked_add(blocks_needed).ok_or("LBA overflow")?;
    if end_lba > block_count {
        return Err("I/O request exceeds device capacity");
    }
    Ok(())
}
