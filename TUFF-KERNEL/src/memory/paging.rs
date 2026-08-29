use super::frame_allocator::{CanonicalFrameAllocator, FRAME_ALLOCATOR};
use crate::boot::boot_info::BootInfo;
use core::arch::asm;
use core::arch::x86_64::__cpuid;

#[path = "paging_policy.rs"]
mod paging_policy;

use paging_policy::{CACHE_DISABLE, NO_EXECUTE, PRESENT, UNCACHEABLE, WRITABLE, WRITE_THROUGH};

const HUGE_PAGE: u64 = 1 << 7;
const PHYS_ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;
const PAGE_SIZE_2MIB: u64 = 2 * 1024 * 1024;
const IDENTITY_LIMIT: u64 = 1 << 47;

pub const NORMAL_MEMORY: u64 = paging_policy::NORMAL_MEMORY;
pub const KERNEL_DATA: u64 = NORMAL_MEMORY;

pub struct PagingInfo {
    pub mapped_2mib_leaves: u64,
    pub page_table_frames: u64,
    pub highest_mapped_phys_end: u64,
}

#[derive(Clone, Copy)]
enum MappingKind {
    Generic,
    Kernel,
    Framebuffer,
}

fn align_down_2mib(addr: u64) -> u64 {
    addr & !(PAGE_SIZE_2MIB - 1)
}

fn align_up_2mib(addr: u64) -> Result<u64, &'static str> {
    addr.checked_add(PAGE_SIZE_2MIB - 1)
        .map(|value| value & !(PAGE_SIZE_2MIB - 1))
        .ok_or("2MiB alignment overflow")
}

unsafe fn zero_page(page: u64) {
    core::ptr::write_bytes(page as *mut u8, 0, 4096);
}

unsafe fn get_or_allocate_table(
    table_phys: u64,
    index: u64,
    frame_alloc: &mut CanonicalFrameAllocator,
    pt_frames: &mut u64,
) -> Result<u64, &'static str> {
    let entry_ptr = (table_phys as *mut u64).add(index as usize);
    let entry = *entry_ptr;
    if entry & PRESENT != 0 {
        if entry & HUGE_PAGE != 0 {
            return Err("huge page found in a page-table parent");
        }
        return Ok(entry & PHYS_ADDR_MASK);
    }

    let new_table_phys = frame_alloc
        .allocate_frame()
        .ok_or("failed to allocate page-table frame")?;
    *pt_frames = pt_frames
        .checked_add(1)
        .ok_or("page-table frame count overflow")?;
    zero_page(new_table_phys);
    *entry_ptr = new_table_phys | PRESENT | WRITABLE;
    Ok(new_table_phys)
}

fn descriptor_range(
    desc: &uefi::table::boot::MemoryDescriptor,
) -> Result<Option<(u64, u64)>, &'static str> {
    if desc.page_count == 0 {
        return Ok(None);
    }
    let len = desc
        .page_count
        .checked_mul(4096)
        .ok_or("memory descriptor size overflow")?;
    let end = desc
        .phys_start
        .checked_add(len)
        .ok_or("memory descriptor end overflow")?;
    Ok(Some((desc.phys_start, end)))
}

fn range_covered(
    descriptors: &[uefi::table::boot::MemoryDescriptor],
    start: u64,
    len: u64,
) -> Result<bool, &'static str> {
    for desc in descriptors {
        descriptor_range(desc)?;
    }
    paging_policy::range_covered(
        descriptors
            .iter()
            .filter_map(|desc| descriptor_range(desc).ok().flatten()),
        start,
        len,
    )
}

fn ranges_overlap(
    a_start: u64,
    a_len: u64,
    b_start: u64,
    b_len: u64,
) -> Result<bool, &'static str> {
    paging_policy::ranges_overlap(a_start, a_len, b_start, b_len)
}

fn generic_mapping_flags(memory_type: uefi::table::boot::MemoryType) -> u64 {
    let policy_type = match memory_type {
        uefi::table::boot::MemoryType::LOADER_CODE => paging_policy::GenericMemoryType::LoaderCode,
        uefi::table::boot::MemoryType::BOOT_SERVICES_CODE => {
            paging_policy::GenericMemoryType::BootServicesCode
        }
        uefi::table::boot::MemoryType::RUNTIME_SERVICES_CODE => {
            paging_policy::GenericMemoryType::RuntimeServicesCode
        }
        uefi::table::boot::MemoryType::MMIO | uefi::table::boot::MemoryType::MMIO_PORT_SPACE => {
            paging_policy::GenericMemoryType::Mmio
        }
        _ => paging_policy::GenericMemoryType::Other,
    };
    paging_policy::generic_mapping_flags(policy_type)
}

fn nx_capability_supported(max_extended_leaf: u32, feature_edx: u32) -> bool {
    paging_policy::nx_capability_supported(max_extended_leaf, feature_edx)
}

unsafe fn map_range_2mib(
    root: u64,
    start: u64,
    len: u64,
    flags: u64,
    kind: MappingKind,
    frame_alloc: &mut CanonicalFrameAllocator,
    pt_frames: &mut u64,
    mapped_leaves: &mut u64,
    highest_mapped: &mut u64,
) -> Result<(), &'static str> {
    if len == 0 {
        return Ok(());
    }
    let end = start.checked_add(len).ok_or("mapping range overflow")?;
    if end > IDENTITY_LIMIT {
        return Err("mapping range exceeds four-level identity limit");
    }
    let mut addr = align_down_2mib(start);
    let end_aligned = align_up_2mib(end)?;
    while addr < end_aligned {
        let pml4_idx = (addr >> 39) & 0x1ff;
        let pdpt_idx = (addr >> 30) & 0x1ff;
        let pd_idx = (addr >> 21) & 0x1ff;
        let pdpt = get_or_allocate_table(root, pml4_idx, frame_alloc, pt_frames)?;
        let pd = get_or_allocate_table(pdpt, pdpt_idx, frame_alloc, pt_frames)?;
        let pde_ptr = (pd as *mut u64).add(pd_idx as usize);
        let existing = *pde_ptr;
        if existing & PRESENT != 0 && (existing & PHYS_ADDR_MASK) != addr {
            return Err("conflicting 2MiB identity mapping");
        }

        let mut leaf_flags = flags | HUGE_PAGE;
        if existing & PRESENT != 0 {
            if matches!(kind, MappingKind::Kernel) && existing & CACHE_DISABLE != 0 {
                return Err("kernel image overlaps an MMIO/framebuffer leaf");
            }
            if matches!(kind, MappingKind::Framebuffer) && existing & NO_EXECUTE == 0 {
                return Err("framebuffer overlaps an executable kernel leaf");
            }
            if existing & CACHE_DISABLE != 0 {
                leaf_flags |= CACHE_DISABLE | WRITE_THROUGH | NO_EXECUTE;
            } else if matches!(kind, MappingKind::Generic) {
                leaf_flags |= NO_EXECUTE;
            }
            *pde_ptr = (existing & PHYS_ADDR_MASK) | leaf_flags;
        } else {
            *pde_ptr = addr | leaf_flags;
            *mapped_leaves = mapped_leaves
                .checked_add(1)
                .ok_or("mapped leaf count overflow")?;
        }
        *highest_mapped = core::cmp::max(
            *highest_mapped,
            addr.checked_add(PAGE_SIZE_2MIB)
                .ok_or("mapped range overflow")?,
        );
        addr = addr
            .checked_add(PAGE_SIZE_2MIB)
            .ok_or("mapping iteration overflow")?;
    }
    Ok(())
}

pub unsafe fn init_paging(boot_info: &BootInfo) -> Result<PagingInfo, &'static str> {
    serial_println!("TUFF-COMMANDER [PAG-OPT]: Initializing dynamic sparse Paging...");
    if !boot_info.memory_map_captured || boot_info.memory_map_addr == 0 {
        return Err("memory map not captured");
    }
    if boot_info.memory_map_entry_count == 0 || boot_info.memory_map_entry_count > 1024 {
        return Err("invalid memory map descriptor count");
    }
    let map_bytes = boot_info
        .memory_map_entry_count
        .checked_mul(core::mem::size_of::<uefi::table::boot::MemoryDescriptor>() as u64)
        .ok_or("memory map size overflow")?;
    boot_info
        .memory_map_addr
        .checked_add(map_bytes)
        .ok_or("memory map address overflow")?;

    let descriptors = core::slice::from_raw_parts(
        boot_info.memory_map_addr as *const uefi::table::boot::MemoryDescriptor,
        boot_info.memory_map_entry_count as usize,
    );
    let kernel_start = boot_info.kernel_image_addr;
    let kernel_len = boot_info.kernel_image_size;
    if kernel_start == 0 || kernel_len == 0 {
        return Err("kernel image bounds are missing");
    }
    let kernel_end = kernel_start
        .checked_add(kernel_len)
        .ok_or("kernel image range overflow")?;
    if kernel_end > IDENTITY_LIMIT || !range_covered(descriptors, kernel_start, kernel_len)? {
        return Err("kernel image is not covered by the final memory map or identity limit");
    }

    let rsp: u64;
    asm!("mov {}, rsp", out(reg) rsp);
    if rsp >= IDENTITY_LIMIT || !range_covered(descriptors, rsp, 1)? {
        return Err("current RSP is not covered by the final memory map or identity limit");
    }

    if boot_info.framebuffer_addr != 0 && boot_info.framebuffer_size != 0 {
        let framebuffer_end = boot_info
            .framebuffer_addr
            .checked_add(boot_info.framebuffer_size)
            .ok_or("framebuffer range overflow")?;
        if framebuffer_end > IDENTITY_LIMIT
            || ranges_overlap(
                kernel_start,
                kernel_len,
                boot_info.framebuffer_addr,
                boot_info.framebuffer_size,
            )?
        {
            return Err("kernel image and framebuffer overlap or exceed identity limit");
        }
    }

    enable_nx_bit()?;
    let mut frame_alloc = FRAME_ALLOCATOR.lock();
    let pml4_phys = frame_alloc
        .allocate_frame()
        .ok_or("failed to allocate PML4")?;
    zero_page(pml4_phys);
    let mut mapped_leaves = 0;
    let mut pt_frames = 1;
    let mut highest_mapped = 0;

    for desc in descriptors {
        let Some((start, end)) = descriptor_range(desc)? else {
            continue;
        };
        if start >= IDENTITY_LIMIT {
            continue;
        }
        let mapped_end = core::cmp::min(end, IDENTITY_LIMIT);
        let flags = generic_mapping_flags(desc.ty);
        map_range_2mib(
            pml4_phys,
            start,
            mapped_end
                .checked_sub(start)
                .ok_or("descriptor clipping underflow")?,
            flags,
            MappingKind::Generic,
            &mut frame_alloc,
            &mut pt_frames,
            &mut mapped_leaves,
            &mut highest_mapped,
        )?;
    }
    map_range_2mib(
        pml4_phys,
        kernel_start,
        kernel_len,
        PRESENT | WRITABLE,
        MappingKind::Kernel,
        &mut frame_alloc,
        &mut pt_frames,
        &mut mapped_leaves,
        &mut highest_mapped,
    )?;
    if boot_info.framebuffer_addr != 0 && boot_info.framebuffer_size != 0 {
        map_range_2mib(
            pml4_phys,
            boot_info.framebuffer_addr,
            boot_info.framebuffer_size,
            UNCACHEABLE,
            MappingKind::Framebuffer,
            &mut frame_alloc,
            &mut pt_frames,
            &mut mapped_leaves,
            &mut highest_mapped,
        )?;
    }
    drop(frame_alloc);

    asm!("mov cr3, {}", in(reg) pml4_phys);
    serial_println!("=> Paging: sparse 2MiB identity map active; generic firmware ranges RW+NX; kernel image temporary coarse executable; MMIO/framebuffer NX+uncacheable.");
    Ok(PagingInfo {
        mapped_2mib_leaves: mapped_leaves,
        page_table_frames: pt_frames,
        highest_mapped_phys_end: highest_mapped,
    })
}

unsafe fn enable_nx_bit() -> Result<(), &'static str> {
    let max_extended_leaf = __cpuid(0x8000_0000).eax;
    if max_extended_leaf < 0x8000_0001 {
        return Err("CPU does not expose extended feature leaf");
    }
    if !nx_capability_supported(max_extended_leaf, __cpuid(0x8000_0001).edx) {
        return Err("CPU does not support NX");
    }
    let efer_msr = 0xC0000080u32;
    let mut low: u32;
    let high: u32;
    asm!("rdmsr", in("ecx") efer_msr, out("eax") low, out("edx") high);
    low |= 1 << 11;
    asm!("wrmsr", in("ecx") efer_msr, in("eax") low, in("edx") high);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_loader_code_is_nx() {
        assert_ne!(
            generic_mapping_flags(paging_policy::GenericMemoryType::LoaderCode) & NO_EXECUTE,
            0
        );
    }

    #[test]
    fn generic_boot_services_code_is_nx() {
        assert_ne!(
            generic_mapping_flags(paging_policy::GenericMemoryType::BootServicesCode) & NO_EXECUTE,
            0
        );
    }

    #[test]
    fn generic_runtime_services_code_is_nx() {
        assert_ne!(
            generic_mapping_flags(paging_policy::GenericMemoryType::RuntimeServicesCode)
                & NO_EXECUTE,
            0
        );
    }

    #[test]
    fn kernel_image_leaf_is_explicitly_executable() {
        assert_eq!(paging_policy::KERNEL_TEXT & NO_EXECUTE, 0);
        assert_eq!(NORMAL_MEMORY & NO_EXECUTE, NO_EXECUTE);
    }

    #[test]
    fn mmio_leaf_is_nx_uncacheable() {
        let flags = generic_mapping_flags(uefi::table::boot::MemoryType::MMIO);
        assert_eq!(
            flags & (NO_EXECUTE | CACHE_DISABLE | WRITE_THROUGH),
            NO_EXECUTE | CACHE_DISABLE | WRITE_THROUGH
        );
    }

    #[test]
    fn framebuffer_leaf_is_nx_uncacheable() {
        assert_eq!(
            UNCACHEABLE & (NO_EXECUTE | CACHE_DISABLE | WRITE_THROUGH),
            NO_EXECUTE | CACHE_DISABLE | WRITE_THROUGH
        );
    }

    #[test]
    fn kernel_framebuffer_overlap_is_rejected() {
        assert!(ranges_overlap(0x2000, 0x2000, 0x3000, 0x1000).unwrap());
        assert!(!ranges_overlap(0x2000, 0x1000, 0x3000, 0x1000).unwrap());
    }

    #[test]
    fn kernel_image_coverage_failure_is_rejected() {
        let descriptor = uefi::table::boot::MemoryDescriptor {
            ty: uefi::table::boot::MemoryType::CONVENTIONAL,
            pad: 0,
            phys_start: 0x1000,
            virt_start: 0,
            page_count: 1,
            att: uefi::table::boot::MemoryAttribute::empty(),
        };
        assert!(!range_covered(core::slice::from_ref(&descriptor), 0x1000, 0x2000).unwrap());
    }

    #[test]
    fn rsp_coverage_failure_is_rejected() {
        let descriptor = uefi::table::boot::MemoryDescriptor {
            ty: uefi::table::boot::MemoryType::CONVENTIONAL,
            pad: 0,
            phys_start: 0x1000,
            virt_start: 0,
            page_count: 1,
            att: uefi::table::boot::MemoryAttribute::empty(),
        };
        assert!(!range_covered(core::slice::from_ref(&descriptor), 0x3000, 1).unwrap());
    }

    #[test]
    fn nx_unsupported_cpu_path_is_rejected() {
        assert!(!nx_capability_supported(0x8000_0001, 0));
        assert!(!nx_capability_supported(0x8000_0000, 1 << 20));
        assert!(nx_capability_supported(0x8000_0001, 1 << 20));
    }
}
