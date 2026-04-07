use uefi::prelude::*;
use uefi::table::boot::MemoryType;
use log::{info, warn};

/// TUFF-OS 物理メモリ管理 (PMM)
/// 空き物理メモリ領域から4KiB単位でページを切り出す「Bump Allocator」
pub struct PhysicalMemoryManager {
    next_free_phys_addr: u64,
    end_phys_addr: u64,
}

static mut PMM: Option<PhysicalMemoryManager> = None;

pub fn init_pmm(system_table: &SystemTable<Boot>) {
    info!("TUFF-COMMANDER [MEM-02]: Initializing Physical Memory Manager (PMM)...");

    let bt = system_table.boot_services();
    let map_size = bt.memory_map_size();
    
    // メモリマップバッファの確保 (UEFIアロケータを使用)
    let mut buffer = alloc::vec::Vec::with_capacity(map_size.map_size + 8192);
    buffer.resize(map_size.map_size + 8192, 0);

    match bt.memory_map(&mut buffer) {
        Ok(descriptors) => {
            // 最大の「通常の空きメモリ (CONVENTIONAL)」領域を探す
            let mut largest_region_start = 0;
            let mut largest_region_pages = 0;
            
            for desc in descriptors.entries() {
                if desc.ty == MemoryType::CONVENTIONAL && desc.page_count > largest_region_pages {
                    largest_region_start = desc.phys_start;
                    largest_region_pages = desc.page_count;
                }
            }

            if largest_region_pages > 0 {
                info!("=> PMM: Found largest region at 0x{:x} ({} pages)", 
                      largest_region_start, largest_region_pages);
                
                unsafe {
                    PMM = Some(PhysicalMemoryManager {
                        next_free_phys_addr: largest_region_start,
                        end_phys_addr: largest_region_start + (largest_region_pages * 4096),
                    });
                }
            } else {
                warn!("=> PMM: No conventional memory found!");
            }
        },
        Err(e) => {
            warn!("Failed to retrieve memory map for PMM: {:?}", e);
        }
    }
}

/// 4KiBの物理ページを1つ確保します
pub fn allocate_page() -> Option<u64> {
    unsafe {
        if let Some(ref mut pmm) = PMM {
            if pmm.next_free_phys_addr + 4096 <= pmm.end_phys_addr {
                let addr = pmm.next_free_phys_addr;
                pmm.next_free_phys_addr += 4096;
                return Some(addr);
            }
        }
    }
    None
}

pub fn inspect_memory_map(system_table: &SystemTable<Boot>) {
    info!("TUFF-COMMANDER [MEM-01]: Current Memory Map Inspection...");

    let bt = system_table.boot_services();
    let map_size = bt.memory_map_size();
    let mut buffer = alloc::vec::Vec::with_capacity(map_size.map_size + 8192);
    buffer.resize(map_size.map_size + 8192, 0);

    if let Ok(descriptors) = bt.memory_map(&mut buffer) {
        let mut usable_pages = 0;
        let mut mmio_pages = 0;
        
        for desc in descriptors.entries() {
            match desc.ty {
                MemoryType::CONVENTIONAL => usable_pages += desc.page_count,
                MemoryType::MMIO => mmio_pages += desc.page_count,
                _ => {}
            }
        }
        
        info!("=> Physical Free Pool: {} pages (~{} MB)", usable_pages, (usable_pages * 4096) / (1024 * 1024));
        info!("=> MMIO Available: {} pages (~{} MB)", mmio_pages, (mmio_pages * 4096) / (1024 * 1024));
    }
}
