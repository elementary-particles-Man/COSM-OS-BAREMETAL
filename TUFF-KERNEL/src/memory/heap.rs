use super::frame_allocator::{FRAME_ALLOCATOR, PAGE_SIZE};
use core::sync::atomic::{AtomicBool, Ordering};
use linked_list_allocator::LockedHeap;

pub const DESIRED_HEAP_SIZE: u64 = 32 * 1024 * 1024;
pub const MIN_HEAP_SIZE: u64 = 4 * 1024 * 1024;

#[cfg(any(target_os = "uefi", target_os = "none"))]
#[global_allocator]
static ALLOCATOR: LockedHeap = LockedHeap::empty();

#[cfg(not(any(target_os = "uefi", target_os = "none")))]
static ALLOCATOR: LockedHeap = LockedHeap::empty();

pub struct HeapInfo {
    pub start_addr: u64,
    pub size: u64,
}

static HEAP_INITIALIZED: AtomicBool = AtomicBool::new(false);

pub fn init() -> Result<HeapInfo, &'static str> {
    if HEAP_INITIALIZED.swap(true, Ordering::SeqCst) {
        return Err("Heap already initialized");
    }

    let mut frame_allocator = FRAME_ALLOCATOR.lock();

    let mut target_size = DESIRED_HEAP_SIZE;
    let mut heap_addr = None;

    while target_size >= MIN_HEAP_SIZE {
        let num_frames = target_size / PAGE_SIZE;
        if let Some(addr) = frame_allocator.allocate_contiguous(num_frames) {
            heap_addr = Some(addr);
            break;
        }
        target_size /= 2;
    }

    if let Some(addr) = heap_addr {
        unsafe {
            ALLOCATOR.lock().init(addr as *mut u8, target_size as usize);
        }
        Ok(HeapInfo {
            start_addr: addr,
            size: target_size,
        })
    } else {
        HEAP_INITIALIZED.store(false, Ordering::SeqCst);
        Err("Failed to allocate contiguous frames for heap")
    }
}
