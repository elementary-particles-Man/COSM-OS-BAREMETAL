use crate::boot::boot_info::BootInfo;
use crate::boot::boot_info::{BootMemoryDescriptorV1, BOOT_MEMORY_TYPE_CONVENTIONAL};
use spin::Mutex;

// Provide the pure core implementation
#[path = "region_allocator.rs"]
mod region_allocator;

pub use region_allocator::{FrameAllocatorStats, MemoryRegion, BOUNDARY_FRAME, PAGE_SIZE};

pub struct CanonicalFrameAllocator {
    core: region_allocator::RegionAllocator,
    initialized: bool,
}

impl CanonicalFrameAllocator {
    pub const fn empty() -> Self {
        CanonicalFrameAllocator {
            core: region_allocator::RegionAllocator::empty(),
            initialized: false,
        }
    }

    pub fn init(&mut self, boot_info: &BootInfo) -> Result<FrameAllocatorStats, &'static str> {
        if self.initialized {
            return Err("FrameAllocator already initialized");
        }
        if boot_info.memory_map_addr == 0 || boot_info.memory_map_entry_count == 0 {
            return Err("Invalid BootInfo memory map");
        }

        let kernel_start = boot_info.kernel_image_addr;
        let kernel_end = kernel_start
            .checked_add(boot_info.kernel_image_size)
            .ok_or("Kernel image address overflow")?;
        let kernel_start_frame = kernel_start / PAGE_SIZE;
        let kernel_end_frame = kernel_end
            .checked_add(PAGE_SIZE)
            .and_then(|x| x.checked_sub(1))
            .map(|x| x / PAGE_SIZE)
            .ok_or("Kernel end frame overflow")?;

        let descriptors = unsafe {
            ::core::slice::from_raw_parts(
                boot_info.memory_map_addr as *const BootMemoryDescriptorV1,
                boot_info.memory_map_entry_count as usize,
            )
        };

        // First pass: validate all CONVENTIONAL regions and fail-closed if any malformed
        for desc in descriptors {
            if desc.memory_type == BOOT_MEMORY_TYPE_CONVENTIONAL {
                region_allocator::checked_frame_range(desc.phys_start, desc.page_count)?;
            }
        }

        // Second pass: extract valid frame ranges. unwrap is safe because we just validated above.
        let conventional_iter = descriptors.iter().filter_map(|desc| {
            if desc.memory_type == BOOT_MEMORY_TYPE_CONVENTIONAL {
                region_allocator::checked_frame_range(desc.phys_start, desc.page_count).unwrap()
            } else {
                None
            }
        });

        let stats =
            self.core
                .init_from_ranges(conventional_iter, kernel_start_frame, kernel_end_frame)?;
        self.initialized = true;
        Ok(stats)
    }

    pub fn activate_extended_memory(&mut self) -> Result<u64, &'static str> {
        if !self.initialized {
            return Err("Cannot activate extended memory before initialization");
        }
        self.core.activate_extended_memory()
    }

    pub fn allocate_frame(&mut self) -> Option<u64> {
        if !self.initialized {
            return None;
        }
        self.core.allocate_frame()
    }

    pub fn allocate_contiguous(&mut self, num_frames: u64) -> Option<u64> {
        if !self.initialized {
            return None;
        }
        self.core.allocate_contiguous(num_frames)
    }

    pub fn get_stats(&self) -> FrameAllocatorStats {
        self.core.get_stats()
    }
}

pub static FRAME_ALLOCATOR: Mutex<CanonicalFrameAllocator> =
    Mutex::new(CanonicalFrameAllocator::empty());
