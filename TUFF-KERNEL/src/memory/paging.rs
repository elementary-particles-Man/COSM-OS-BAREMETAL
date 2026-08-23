use super::frame_allocator::FRAME_ALLOCATOR;
use crate::boot::boot_info::BootInfo;
use core::arch::asm;

/// ページテーブルのエントリ属性 (Page Table Entry Flags)
const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const HUGE_PAGE: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63; // NX Bit (Execute Disable)
const CACHE_DISABLE: u64 = 1 << 4;
const WRITE_THROUGH: u64 = 1 << 3;

pub const UNCACHEABLE: u64 = PRESENT | WRITABLE | CACHE_DISABLE | WRITE_THROUGH | NO_EXECUTE;
pub const NORMAL_MEMORY: u64 = PRESENT | WRITABLE;
pub const KERNEL_TEXT: u64 = PRESENT; // Executable RX
pub const KERNEL_DATA: u64 = PRESENT | WRITABLE | NO_EXECUTE; // RW + NX

pub unsafe fn init_paging(boot_info: &BootInfo) -> Result<(), &'static str> {
    serial_println!("TUFF-COMMANDER [PAG-OPT]: Initializing Paging (NXE bit enabled)...");

    // CPU の NXE (No-Execute Enable) ビットを有効化
    enable_nx_bit();

    let mut frame_alloc = FRAME_ALLOCATOR.lock();

    let pml4_phys = frame_alloc
        .allocate_frame()
        .ok_or("Failed to allocate PML4")?;
    let pml4 = pml4_phys as *mut u64;
    for i in 0..512 {
        *pml4.add(i) = 0;
    }

    let pdpt_phys = frame_alloc
        .allocate_frame()
        .ok_or("Failed to allocate PDPT")?;
    let pdpt = pdpt_phys as *mut u64;
    for i in 0..512 {
        *pdpt.add(i) = 0;
    }

    *pml4.add(0) = pdpt_phys | NORMAL_MEMORY;

    // Get slice of captured memory map descriptors
    let mmap_slice = if boot_info.memory_map_captured && boot_info.memory_map_addr != 0 {
        core::slice::from_raw_parts(
            boot_info.memory_map_addr as *const uefi::table::boot::MemoryDescriptor,
            boot_info.memory_map_entry_count as usize,
        )
    } else {
        &[]
    };

    for pdpt_idx in 0..4 {
        let pd_phys = frame_alloc
            .allocate_frame()
            .ok_or("Failed to allocate PD")?;
        let pd = pd_phys as *mut u64;
        for i in 0..512 {
            *pd.add(i) = 0;
        }

        *pdpt.add(pdpt_idx) = pd_phys | NORMAL_MEMORY;

        for pd_idx in 0..512 {
            let pdpt_base = (pdpt_idx as u64).checked_mul(1024 * 1024 * 1024).unwrap();
            let pd_base = (pd_idx as u64).checked_mul(2 * 1024 * 1024).unwrap();
            let phys_addr = pdpt_base.checked_add(pd_base).unwrap();

            let page_start = phys_addr;
            let page_end = phys_addr.checked_add(2 * 1024 * 1024).unwrap();

            let mut is_executable = false;
            let mut is_mmio = false;

            // Check if the page overlaps with the kernel image range
            if boot_info.kernel_image_size > 0 && boot_info.kernel_image_addr > 0 {
                let k_start = boot_info.kernel_image_addr;
                let k_end = k_start.checked_add(boot_info.kernel_image_size).unwrap();
                if page_start < k_end && page_end > k_start {
                    is_executable = true;
                }
            }

            // Check captured memory map descriptors for MMIO and other code areas
            for desc in mmap_slice {
                let desc_start = desc.phys_start;
                let desc_size = desc.page_count.checked_mul(4096).unwrap();
                let desc_end = desc_start.checked_add(desc_size).unwrap();
                if page_start < desc_end && page_end > desc_start {
                    match desc.ty {
                        uefi::table::boot::MemoryType::MMIO
                        | uefi::table::boot::MemoryType::MMIO_PORT_SPACE => {
                            is_mmio = true;
                        }
                        uefi::table::boot::MemoryType::RUNTIME_SERVICES_CODE
                        | uefi::table::boot::MemoryType::LOADER_CODE => {
                            is_executable = true;
                        }
                        _ => {}
                    }
                }
            }

            let mut flags = PRESENT;

            if is_mmio {
                // MMIO: RW + NX + uncacheable
                flags |= WRITABLE | NO_EXECUTE | CACHE_DISABLE | WRITE_THROUGH;
            } else if is_executable {
                // Code (Kernel Image / Runtime / Boot code): RW + Executable (no NX)
                flags |= WRITABLE;
            } else {
                // Conventional memory (Heap, Stack, LoaderData, etc.): RW + NX
                flags |= WRITABLE | NO_EXECUTE;
            }

            *pd.add(pd_idx) = phys_addr | flags | HUGE_PAGE;
        }
    }

    // Explicitly drop frame allocator lock before writing to CR3
    drop(frame_alloc);

    asm!("mov cr3, {}", in(reg) pml4_phys);
    serial_println!("=> Paging: 4GB NX-divided Identity map active. NXE CPU bit enabled.");
    Ok(())
}

unsafe fn enable_nx_bit() {
    // EFER (Extended Feature Enable Register) の 11ビット目 (NXE) を立てる
    let efer_msr = 0xC0000080u32;
    let mut low: u32;
    let mut high: u32;
    asm!("rdmsr", in("ecx") efer_msr, out("eax") low, out("edx") high);
    low |= 1 << 11;
    asm!("wrmsr", in("ecx") efer_msr, in("eax") low, in("edx") high);
}
