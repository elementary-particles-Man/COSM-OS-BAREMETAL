use linked_list_allocator::LockedHeap;
use uefi::prelude::*;
use uefi::table::boot::MemoryType;

const PAGE_SIZE: u64 = 4096;
const DESIRED_HEAP_SIZE: u64 = 32 * 1024 * 1024;
const MIN_HEAP_SIZE: u64 = 4 * 1024 * 1024;

#[global_allocator]
static ALLOCATOR: LockedHeap = LockedHeap::empty();

pub struct PhysicalMemoryManager {
    next_free_phys_addr: u64,
    end_phys_addr: u64,
}

static mut PMM: Option<PhysicalMemoryManager> = None;

pub fn init_memory(system_table: &SystemTable<Boot>) {
    serial_println!("TUFF-COMMANDER [MEM-02]: Asserting Sovereignty over Memory...");

    let bt = system_table.boot_services();
    let mut map_buffer = [0u8; 16384];

    match bt.memory_map(&mut map_buffer) {
        Ok(descriptors) => {
            let mut largest_region_start = 0;
            let mut largest_region_pages = 0;

            for desc in descriptors.entries() {
                if desc.ty == MemoryType::CONVENTIONAL && desc.page_count > largest_region_pages {
                    largest_region_start = desc.phys_start;
                    largest_region_pages = desc.page_count;
                }
            }

            if largest_region_pages == 0 {
                serial_println!("=> PMM: FATAL: No conventional memory found!");
                return;
            }

            let region_size = largest_region_pages.saturating_mul(PAGE_SIZE);
            let heap_size = core::cmp::min(DESIRED_HEAP_SIZE, region_size);

            if heap_size < MIN_HEAP_SIZE {
                serial_println!(
                    "=> PMM: FATAL: Largest conventional region too small: {} bytes",
                    region_size
                );
                return;
            }

            serial_println!(
                "=> PMM: Largest region at 0x{:x} ({} pages, ~{} MB)",
                largest_region_start,
                largest_region_pages,
                region_size / (1024 * 1024)
            );

            unsafe {
                PMM = Some(PhysicalMemoryManager {
                    next_free_phys_addr: largest_region_start,
                    end_phys_addr: largest_region_start + region_size,
                });

                ALLOCATOR
                    .lock()
                    .init(largest_region_start as *mut u8, heap_size as usize);

                if let Some(ref mut pmm) = PMM {
                    pmm.next_free_phys_addr = pmm.next_free_phys_addr.saturating_add(heap_size);
                }
            }

            serial_println!(
                "=> Heap: {} MB Sovereign Heap established.",
                heap_size / (1024 * 1024)
            );
        }
        Err(e) => {
            serial_println!("=> PMM: FATAL: Failed to retrieve memory map: {:?}", e);
        }
    }
}

pub fn allocate_page() -> Option<u64> {
    unsafe {
        if let Some(ref mut pmm) = PMM {
            if pmm.next_free_phys_addr + PAGE_SIZE <= pmm.end_phys_addr {
                let addr = pmm.next_free_phys_addr;
                pmm.next_free_phys_addr += PAGE_SIZE;
                return Some(addr);
            }
        }
    }
    None
}

pub fn inspect_memory_map(system_table: &SystemTable<Boot>) {
    let bt = system_table.boot_services();
    let mut buffer = [0u8; 16384];

    if let Ok(descriptors) = bt.memory_map(&mut buffer) {
        let mut usable_pages = 0;

        for desc in descriptors.entries() {
            if desc.ty == MemoryType::CONVENTIONAL {
                usable_pages += desc.page_count;
            }
        }
        serial_println!(
            "TUFF-COMMANDER [MEM-01]: Physical Free Pool: {} pages (~{} MB)",
            usable_pages,
            (usable_pages * PAGE_SIZE) / (1024 * 1024)
        );
    }
}
