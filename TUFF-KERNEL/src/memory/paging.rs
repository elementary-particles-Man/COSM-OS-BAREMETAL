#[derive(Debug, PartialEq, Eq)]
pub enum PagingState {
    RequiresFrameAllocator,
    Ready,
}

pub struct PagingPlan {
    pub state: PagingState,
}

impl PagingPlan {
    pub const fn pending() -> Self {
        Self {
            state: PagingState::RequiresFrameAllocator,
        }
    }
}

// x86_64 Page Table Entry Flags
pub const PAGE_PRESENT: u64 = 1 << 0;
pub const PAGE_WRITABLE: u64 = 1 << 1;
pub const PAGE_USER_ACCESSIBLE: u64 = 1 << 2;
pub const PAGE_WRITE_THROUGH: u64 = 1 << 3;
pub const PAGE_CACHE_DISABLE: u64 = 1 << 4;
pub const PAGE_ACCESSED: u64 = 1 << 5;
pub const PAGE_DIRTY: u64 = 1 << 6;
pub const PAGE_HUGE_PAGE: u64 = 1 << 7;
pub const PAGE_GLOBAL: u64 = 1 << 8;
pub const PAGE_NO_EXECUTE: u64 = 1 << 63;

// Attribute groups for different memory types
pub const KERNEL_CODE_FLAGS: u64 = PAGE_PRESENT;
pub const KERNEL_DATA_FLAGS: u64 = PAGE_PRESENT | PAGE_WRITABLE | PAGE_NO_EXECUTE;
pub const NORMAL_MEMORY_FLAGS: u64 = PAGE_PRESENT | PAGE_WRITABLE | PAGE_NO_EXECUTE;
pub const MMIO_FLAGS: u64 = PAGE_PRESENT | PAGE_WRITABLE | PAGE_NO_EXECUTE | PAGE_CACHE_DISABLE;
pub const PROVISIONAL_IDENTITY_FLAGS: u64 = PAGE_PRESENT | PAGE_WRITABLE;
