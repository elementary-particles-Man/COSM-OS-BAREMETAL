use linked_list_allocator::LockedHeap;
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

use crate::boot::boot_info::BootInfo;

pub fn init_memory(boot_info: &BootInfo) -> Result<(), &'static str> {
    serial_println!("TUFF-COMMANDER [MEM-02]: Asserting Sovereignty over Memory...");

    if !boot_info.memory_map_captured || boot_info.memory_map_addr == 0 {
        serial_println!("=> PMM: FATAL: Captured memory map is missing or invalid!");
        return Err("Memory map is missing or invalid");
    }

    let descriptors = unsafe {
        core::slice::from_raw_parts(
            boot_info.memory_map_addr as *const uefi::table::boot::MemoryDescriptor,
            boot_info.memory_map_entry_count as usize,
        )
    };

    let mut largest_region_start = 0;
    let mut largest_region_pages = 0;

    for desc in descriptors {
        if desc.ty == MemoryType::CONVENTIONAL && desc.page_count > largest_region_pages {
            largest_region_start = desc.phys_start;
            largest_region_pages = desc.page_count;
        }
    }

    if largest_region_pages == 0 {
        serial_println!("=> PMM: FATAL: No conventional memory found in captured map!");
        return Err("No conventional memory found");
    }

    let region_size = largest_region_pages.saturating_mul(PAGE_SIZE);
    let heap_size = core::cmp::min(DESIRED_HEAP_SIZE, region_size);

    if heap_size < MIN_HEAP_SIZE {
        serial_println!(
            "=> PMM: FATAL: Largest conventional region too small: {} bytes",
            region_size
        );
        return Err("Largest conventional region too small");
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
    Ok(())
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

pub fn inspect_memory_map(boot_info: &BootInfo) {
    if !boot_info.memory_map_captured || boot_info.memory_map_addr == 0 {
        serial_println!("TUFF-COMMANDER [MEM-01]: No captured memory map to inspect.");
        return;
    }

    let descriptors = unsafe {
        core::slice::from_raw_parts(
            boot_info.memory_map_addr as *const uefi::table::boot::MemoryDescriptor,
            boot_info.memory_map_entry_count as usize,
        )
    };

    let mut usable_pages = 0;

    for desc in descriptors {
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
