#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalIoError {
    InvalidRequest,
    WriteFailed,
    ReadbackFailed,
    FlushFailed,
}

pub trait BlockIoDevice {
    fn write_blocks(&mut self, lba: u64, buf: &[u8]) -> Result<usize, PhysicalIoError>;
    fn flush_device(&mut self) -> Result<(), PhysicalIoError>;
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, PhysicalIoError>;
}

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

pub trait BlockDevice {
    fn block_size(&self) -> u64;
    fn block_count(&self) -> u64;
    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), &'static str>;
    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), &'static str>;
    fn flush(&mut self) -> Result<(), &'static str>;
}

pub fn validate_range(
    block_size: u64,
    block_count: u64,
    lba: u64,
    len: usize,
) -> Result<u64, &'static str> {
    if block_size == 0 || block_count == 0 || len == 0 {
        return Err("invalid block request");
    }
    let len = u64::try_from(len).map_err(|_| "buffer length overflow")?;
    if len % block_size != 0 {
        return Err("buffer is not block aligned");
    }
    let blocks = len / block_size;
    let end = lba.checked_add(blocks).ok_or("LBA range overflow")?;
    if end > block_count {
        return Err("LBA range out of bounds");
    }
    Ok(blocks)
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
