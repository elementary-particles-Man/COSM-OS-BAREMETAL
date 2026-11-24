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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeometryError {
    InvalidBlockSize,
    UnsupportedSectorSize(u64),
    LbaOverflow,
    ExceedsCapacity { end_sector: u64, capacity: u64 },
    ByteLengthOverflow,
    ZeroByteLength,
}

/// Converts a canonical 4096-byte unit LBA into physical sector addressing.
///
/// Implements checked conversion with capacity and overflow bounds checking:
/// - Supports 512-byte (standard legacy) and 4096-byte (advanced format) physical sectors.
/// - Returns starting physical sector and total sector count for the requested 4096-byte unit.
pub fn canonical_4096_to_physical_sectors(
    canonical_lba: u64,
    sector_size: u64,
    device_capacity_sectors: u64,
) -> Result<(u64, u64), GeometryError> {
    if sector_size != 512 && sector_size != 4096 {
        return Err(GeometryError::UnsupportedSectorSize(sector_size));
    }
    let sectors_per_unit = 4096u64 / sector_size;
    let phys_sector_start = canonical_lba
        .checked_mul(sectors_per_unit)
        .ok_or(GeometryError::LbaOverflow)?;
    let phys_sector_end = phys_sector_start
        .checked_add(sectors_per_unit)
        .ok_or(GeometryError::LbaOverflow)?;
    if phys_sector_end > device_capacity_sectors {
        return Err(GeometryError::ExceedsCapacity {
            end_sector: phys_sector_end,
            capacity: device_capacity_sectors,
        });
    }
    Ok((phys_sector_start, sectors_per_unit))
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
