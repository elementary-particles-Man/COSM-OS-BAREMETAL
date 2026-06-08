use crate::boot::boot_info::BootInfo;

#[derive(Debug, PartialEq, Eq)]
pub enum FrameAllocatorState {
    RequiresBootMemoryMap,
    Ready,
}

pub struct FrameAllocatorPlan {
    pub state: FrameAllocatorState,
}

impl FrameAllocatorPlan {
    pub const fn pending() -> Self {
        Self {
            state: FrameAllocatorState::RequiresBootMemoryMap,
        }
    }

    pub fn from_boot_info(info: &BootInfo) -> Self {
        if info.memory_map_captured && info.memory_map_addr != 0 && info.memory_map_entry_count != 0
        {
            serial_println!(
                "TUFF-MEM [FRAME-ALLOC]: Initializing frame allocator from BootInfo memory map at 0x{:x} ({} descriptors)...",
                info.memory_map_addr,
                info.memory_map_entry_count
            );
            Self {
                state: FrameAllocatorState::Ready,
            }
        } else {
            serial_println!("TUFF-MEM [FRAME-ALLOC]: Failed to initialize: memory map not captured in BootInfo.");
            Self::pending()
        }
    }
}
