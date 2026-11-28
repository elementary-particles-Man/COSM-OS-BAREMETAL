//! Deterministic compute contract shared by Vulkan, SIMD and scalar paths.
//! The kernel owns admission and residency accounting; a backend owns execution.

use alloc::vec::Vec;

pub const INITIAL_RESIDENT_VRAM_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComputePath { Vulkan, SimdAvx, Scalar }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComputeError { ZeroLength, Overflow, OutOfResidentMemory, InvalidHandle }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkloadPlacement { GpuResident, CpuMandatory, FallbackOnly }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkloadContract {
    pub placement: WorkloadPlacement,
    pub min_batch_bytes: usize,
    pub resident: bool,
}

/// Common workload policy used by the kernel boundary and hosted backends.
/// Authority, boot, recovery and publication decisions remain CPU-mandatory.
pub const fn workload_contract(workload: crate::gpu::contract::GpuWorkloadClass) -> WorkloadContract {
    use crate::gpu::contract::GpuWorkloadClass::*;
    match workload {
        MaintenanceHashing => WorkloadContract { placement: WorkloadPlacement::GpuResident, min_batch_bytes: 64 * 1024, resident: true },
        AuditScan => WorkloadContract { placement: WorkloadPlacement::GpuResident, min_batch_bytes: 16 * 1024, resident: true },
        PacketPreclassification => WorkloadContract { placement: WorkloadPlacement::GpuResident, min_batch_bytes: 32 * 1024, resident: true },
        BulkPrefilter | BulkMemoryScan | BulkHashing => WorkloadContract { placement: WorkloadPlacement::GpuResident, min_batch_bytes: 64 * 1024, resident: true },
        Graphics | SceneHashing | SurfaceRegistryScan | SelectionAudit | FramePreflight => WorkloadContract { placement: WorkloadPlacement::GpuResident, min_batch_bytes: 4 * 1024, resident: true },
        UserAuthScan | StorageAuditN | StorageAudit => WorkloadContract { placement: WorkloadPlacement::CpuMandatory, min_batch_bytes: usize::MAX, resident: false },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResidentBuffer { handle: u32, offset: usize, len: usize }

impl ResidentBuffer {
    pub const fn handle(&self) -> u32 { self.handle }
    pub const fn offset(&self) -> usize { self.offset }
    pub const fn len(&self) -> usize { self.len }
}

#[derive(Debug)]
pub struct ResidentArena {
    capacity: usize,
    high_water: usize,
    next_handle: u32,
    free: Vec<(usize, usize)>,
}

impl ResidentArena {
    pub fn new() -> Self {
        Self { capacity: INITIAL_RESIDENT_VRAM_BYTES, high_water: 0, next_handle: 1, free: Vec::new() }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self { capacity, ..Self::new() }
    }

    pub fn capacity(&self) -> usize { self.capacity }
    pub fn high_water(&self) -> usize { self.high_water }

    pub fn reserve(&mut self, len: usize) -> Result<ResidentBuffer, ComputeError> {
        if len == 0 { return Err(ComputeError::ZeroLength); }
        if let Some(index) = self.free.iter().position(|(_, available)| *available >= len) {
            let (offset, available) = self.free.remove(index);
            return Ok(ResidentBuffer { handle: self.issue_handle()?, offset, len: available.min(len) });
        }
        let end = self.high_water.checked_add(len).ok_or(ComputeError::Overflow)?;
        if end > self.capacity { return Err(ComputeError::OutOfResidentMemory); }
        let buffer = ResidentBuffer { handle: self.issue_handle()?, offset: self.high_water, len };
        self.high_water = end;
        Ok(buffer)
    }

    pub fn release(&mut self, buffer: ResidentBuffer) -> Result<(), ComputeError> {
        if buffer.handle == 0 || buffer.len == 0 || buffer.offset.checked_add(buffer.len).is_none()
            || buffer.offset + buffer.len > self.high_water {
            return Err(ComputeError::InvalidHandle);
        }
        self.free.push((buffer.offset, buffer.len));
        Ok(())
    }

    fn issue_handle(&mut self) -> Result<u32, ComputeError> {
        let handle = self.next_handle;
        self.next_handle = self.next_handle.checked_add(1).ok_or(ComputeError::Overflow)?;
        Ok(handle)
    }
}

/// Reference operation for the first Vulkan shader contract: increment u32 values.
/// Backends must preserve this exact wrapping semantic.
pub fn increment_u32_scalar(values: &mut [u32]) {
    for value in values { *value = value.wrapping_add(1); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_reuses_resident_storage_without_high_water_growth() {
        let mut arena = ResidentArena::with_capacity(1024);
        let first = arena.reserve(256).unwrap();
        let high_water = arena.high_water();
        arena.release(first).unwrap();
        let second = arena.reserve(128).unwrap();
        assert_eq!(second.offset(), 0);
        assert_eq!(arena.high_water(), high_water);
    }

    #[test]
    fn scalar_reference_is_wrapping_and_deterministic() {
        let mut values = [0, u32::MAX, 41];
        increment_u32_scalar(&mut values);
        assert_eq!(values, [1, 0, 42]);
    }

    #[test]
    fn workload_contract_keeps_authority_operations_cpu_mandatory() {
        let contract = workload_contract(crate::gpu::contract::GpuWorkloadClass::UserAuthScan);
        assert_eq!(contract.placement, WorkloadPlacement::CpuMandatory);
        assert!(!contract.resident);
        assert_eq!(workload_contract(crate::gpu::contract::GpuWorkloadClass::AuditScan).placement, WorkloadPlacement::GpuResident);
    }
}
