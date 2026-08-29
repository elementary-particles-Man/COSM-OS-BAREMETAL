use linked_list_allocator::LockedHeap;
use uefi::table::boot::MemoryType;

const PAGE_SIZE: u64 = 4096;
const DESIRED_HEAP_SIZE: u64 = 32 * 1024 * 1024;
const MIN_HEAP_SIZE: u64 = 4 * 1024 * 1024;
const LOWER_4G_LIMIT: u64 = 0x1_0000_0000;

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
        return Err("captured memory map is missing or invalid");
    }
    if boot_info.memory_map_entry_count > 512 {
        return Err("captured memory map has too many descriptors");
    }
    let map_bytes = boot_info
        .memory_map_entry_count
        .checked_mul(core::mem::size_of::<uefi::table::boot::MemoryDescriptor>() as u64)
        .ok_or("memory map byte size overflow")?;
    boot_info
        .memory_map_addr
        .checked_add(map_bytes)
        .ok_or("memory map address range overflow")?;

    let descriptors = unsafe {
        core::slice::from_raw_parts(
            boot_info.memory_map_addr as *const uefi::table::boot::MemoryDescriptor,
            boot_info.memory_map_entry_count as usize,
        )
    };

    let mut largest_region_start = 0;
    let mut largest_region_pages = 0;

    for desc in descriptors {
        if desc.ty == MemoryType::CONVENTIONAL && desc.phys_start % PAGE_SIZE == 0 {
            let region_size = desc
                .page_count
                .checked_mul(PAGE_SIZE)
                .ok_or("conventional region size overflow")?;
            let region_end = desc
                .phys_start
                .checked_add(region_size)
                .ok_or("conventional region end overflow")?;
            if region_end <= LOWER_4G_LIMIT && desc.page_count > largest_region_pages {
                largest_region_start = desc.phys_start;
                largest_region_pages = desc.page_count;
            }
        }
    }

    if largest_region_pages == 0 {
        serial_println!("=> PMM: FATAL: No conventional memory found in captured map!");
        return Err("no aligned conventional memory below 4GiB");
    }

    let region_size = largest_region_pages
        .checked_mul(PAGE_SIZE)
        .ok_or("region size overflow")?;
    let heap_size = core::cmp::min(DESIRED_HEAP_SIZE, region_size);

    if heap_size < MIN_HEAP_SIZE {
        serial_println!(
            "=> PMM: FATAL: Largest conventional region too small: {} bytes",
            region_size
        );
        return Err("largest conventional region too small");
    }
    let heap_end = largest_region_start
        .checked_add(heap_size)
        .ok_or("heap end address overflow")?;
    let region_end = largest_region_start
        .checked_add(region_size)
        .ok_or("region end address overflow")?;
    if heap_end > region_end || heap_end > LOWER_4G_LIMIT {
        return Err("heap range exceeds validated region");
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
            end_phys_addr: region_end,
        });

        ALLOCATOR
            .lock()
            .init(largest_region_start as *mut u8, heap_size as usize);

        if let Some(ref mut pmm) = PMM {
            pmm.next_free_phys_addr = heap_end;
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
            if let Some(next) = pmm.next_free_phys_addr.checked_add(PAGE_SIZE) {
                if next <= pmm.end_phys_addr {
                    let addr = pmm.next_free_phys_addr;
                    pmm.next_free_phys_addr = next;
                    return Some(addr);
                }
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
