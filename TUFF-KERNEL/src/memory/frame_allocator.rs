use crate::boot::boot_info::BootInfo;
use crate::boot::boot_info::{
    BootMemoryDescriptorV1, BOOT_HANDOFF_REQUIRED_FLAGS, BOOT_MEMORY_TYPE_BOOT_SERVICES_CODE,
    BOOT_MEMORY_TYPE_BOOT_SERVICES_DATA, BOOT_MEMORY_TYPE_CONVENTIONAL,
    BOOT_MEMORY_TYPE_LOADER_CODE, BOOT_MEMORY_TYPE_LOADER_DATA, MAX_BOOT_MEMORY_DESCRIPTORS,
};
use spin::Mutex;

// Provide the pure core implementation
#[path = "region_allocator.rs"]
mod region_allocator;

pub use region_allocator::{
    FrameAllocatorStats, MemoryRegion, PostExitReclaimStats, BOUNDARY_FRAME, PAGE_SIZE,
};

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

    pub fn reclaim_post_exit_memory(
        &mut self,
        boot_info: &BootInfo,
    ) -> Result<PostExitReclaimStats, &'static str> {
        if !self.initialized {
            return Err("Cannot reclaim memory before initialization");
        }
        boot_info.validate_abi()?;
        if boot_info.handoff_flags & BOOT_HANDOFF_REQUIRED_FLAGS != BOOT_HANDOFF_REQUIRED_FLAGS {
            return Err("Required boot handoff flags are missing");
        }
        if boot_info.memory_map_addr == 0 || boot_info.memory_map_entry_count == 0 {
            return Err("Invalid BootInfo memory map");
        }
        if boot_info.memory_map_entry_count > MAX_BOOT_MEMORY_DESCRIPTORS {
            return Err("BootInfo memory map exceeds descriptor capacity");
        }
        if boot_info.memory_map_addr % core::mem::align_of::<BootMemoryDescriptorV1>() as u64 != 0 {
            return Err("BootInfo memory map is misaligned");
        }
        let map_byte_size = boot_info
            .memory_map_entry_count
            .checked_mul(core::mem::size_of::<BootMemoryDescriptorV1>() as u64)
            .ok_or("BootInfo memory map size overflow")?;
        boot_info
            .memory_map_addr
            .checked_add(map_byte_size)
            .ok_or("BootInfo memory map address overflow")?;

        if boot_info.kernel_image_addr == 0 || boot_info.kernel_image_size == 0 {
            return Err("Invalid kernel image bounds");
        }
        if boot_info.kernel_image_addr % PAGE_SIZE != 0
            || boot_info.kernel_image_size % PAGE_SIZE != 0
        {
            return Err("Kernel image bounds are not page aligned");
        }
        let kernel_end = boot_info
            .kernel_image_addr
            .checked_add(boot_info.kernel_image_size)
            .ok_or("Kernel image address overflow")?;
        let kernel_start_frame = boot_info.kernel_image_addr / PAGE_SIZE;
        let kernel_end_frame = kernel_end / PAGE_SIZE;

        let descriptors = unsafe {
            ::core::slice::from_raw_parts(
                boot_info.memory_map_addr as *const BootMemoryDescriptorV1,
                boot_info.memory_map_entry_count as usize,
            )
        };

        for desc in descriptors {
            if is_post_exit_reclaimable(desc.memory_type) {
                region_allocator::checked_frame_range(desc.phys_start, desc.page_count)?;
            }
        }

        let reclaimable_ranges = descriptors.iter().filter_map(|desc| {
            if is_post_exit_reclaimable(desc.memory_type) {
                region_allocator::checked_frame_range(desc.phys_start, desc.page_count).unwrap()
            } else {
                None
            }
        });
        self.core
            .reclaim_ranges(reclaimable_ranges, kernel_start_frame, kernel_end_frame)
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

fn is_post_exit_reclaimable(memory_type: u32) -> bool {
    matches!(
        memory_type,
        BOOT_MEMORY_TYPE_LOADER_CODE
            | BOOT_MEMORY_TYPE_LOADER_DATA
            | BOOT_MEMORY_TYPE_BOOT_SERVICES_CODE
            | BOOT_MEMORY_TYPE_BOOT_SERVICES_DATA
    )
}

pub static FRAME_ALLOCATOR: Mutex<CanonicalFrameAllocator> =
    Mutex::new(CanonicalFrameAllocator::empty());
