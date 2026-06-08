pub mod compression;
pub mod early_legacy;
pub mod frame_allocator;
pub mod paging;
pub mod pressure;
pub mod zram;

// Phase 1 では未実装のプレースホルダ
pub mod heap;

use crate::boot::boot_info::BootInfo;

#[derive(Debug, PartialEq, Eq)]
pub enum MemoryInitStage {
    HandoffOnly,
    FrameAllocatorPending,
    PagingPending,
    HeapPending,
    PostHeapServicesPending,
}

pub struct BootMemoryPlan {
    stage: MemoryInitStage,
    memory_map_addr: u64,
    memory_map_entry_count: u64,
}

impl BootMemoryPlan {
    pub fn from_boot_info(info: &BootInfo) -> Self {
        // Alignment and overflow checks
        if info.memory_map_addr % 8 != 0 {
            // Log and fallback to HandoffOnly if not aligned
            return Self {
                stage: MemoryInitStage::HandoffOnly,
                memory_map_addr: 0,
                memory_map_entry_count: 0,
            };
        }

        // Calculate actual memory map byte size for precise overflow detection
        let map_byte_size = info
            .memory_map_entry_count
            .saturating_mul(core::mem::size_of::<uefi::table::boot::MemoryDescriptor>() as u64);
        if info.memory_map_addr.checked_add(map_byte_size).is_none() {
            // Overflow detected
            return Self {
                stage: MemoryInitStage::HandoffOnly,
                memory_map_addr: 0,
                memory_map_entry_count: 0,
            };
        }

        let stage = if info.memory_map_addr == 0 || info.memory_map_entry_count == 0 {
            MemoryInitStage::HandoffOnly
        } else {
            MemoryInitStage::FrameAllocatorPending
        };

        Self {
            stage,
            memory_map_addr: info.memory_map_addr,
            memory_map_entry_count: info.memory_map_entry_count,
        }
    }

    pub fn stage(&self) -> &MemoryInitStage {
        &self.stage
    }

    pub fn memory_map(&self) -> Option<(u64, u64)> {
        if self.memory_map_addr == 0 || self.memory_map_entry_count == 0 {
            None
        } else {
            Some((self.memory_map_addr, self.memory_map_entry_count))
        }
    }
}
