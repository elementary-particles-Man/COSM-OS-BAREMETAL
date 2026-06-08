use crate::gpu::contract::GpgpuBufferDescriptor;

#[derive(Debug, PartialEq, Eq)]
pub enum DmaValidationError {
    PhysicalAddrZero,
    LengthZero,
    AddressOverflow,
    Misaligned,
    OutOfBounds,
}

pub fn validate_dma_buffer(buf: &GpgpuBufferDescriptor) -> Result<(), DmaValidationError> {
    if buf.phys_addr == 0 {
        return Err(DmaValidationError::PhysicalAddrZero);
    }
    if buf.len == 0 {
        return Err(DmaValidationError::LengthZero);
    }
    if buf.phys_addr.checked_add(buf.len).is_none() {
        return Err(DmaValidationError::AddressOverflow);
    }
    // Alignment check (e.g. 4KB page alignment)
    if buf.phys_addr % 4096 != 0 {
        return Err(DmaValidationError::Misaligned);
    }

    // Memory map boundary check (Stub)
    // In a real implementation, we would check against the UEFI memory map
    Ok(())
}
