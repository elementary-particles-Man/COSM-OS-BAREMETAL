use super::frame_allocator::{CanonicalFrameAllocator, FRAME_ALLOCATOR};
use crate::boot::boot_info::{
    BootInfo, BootMemoryDescriptorV1, BOOT_MEMORY_DESCRIPTOR_V1_SIZE,
    BOOT_MEMORY_TYPE_BOOT_SERVICES_CODE, BOOT_MEMORY_TYPE_LOADER_CODE, BOOT_MEMORY_TYPE_MMIO,
    BOOT_MEMORY_TYPE_MMIO_PORT_SPACE, BOOT_MEMORY_TYPE_RUNTIME_SERVICES_CODE,
    MAX_BOOT_MEMORY_DESCRIPTORS,
};
use core::arch::asm;
use core::arch::x86_64::__cpuid;

#[path = "paging_policy.rs"]
mod paging_policy;

use paging_policy::{
    NativeDataPageKind, NativeGuardKind, NativeGuardRange, CACHE_DISABLE, KERNEL_DATA,
    KERNEL_RODATA, KERNEL_TEXT, NO_EXECUTE, PRESENT, UNCACHEABLE, WRITABLE,
};

const HUGE_PAGE: u64 = 1 << 7;
const PHYS_ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;
const PAGE_SIZE_2MIB: u64 = 2 * 1024 * 1024;
const IDENTITY_LIMIT: u64 = 1 << 47;

pub const NORMAL_MEMORY: u64 = paging_policy::NORMAL_MEMORY;

#[cfg(feature = "elf-entry")]
extern "C" {
    static __text_start: u8;
    static __rodata_start: u8;
    static __data_start: u8;
    static __bootstrap_stack_guard_bottom: u8;
    static __bootstrap_stack_guard_top: u8;
    static __bootstrap_stack_bottom: u8;
    static __bootstrap_stack_top: u8;
    static __double_fault_stack_guard_bottom: u8;
    static __double_fault_stack_guard_top: u8;
    static __double_fault_stack_bottom: u8;
    static __double_fault_stack_top: u8;
    static __runtime_stack_guard_bottom: u8;
    static __runtime_stack_guard_top: u8;
    static __runtime_stack_bottom: u8;
    static __runtime_stack_top: u8;
}

#[cfg(feature = "elf-entry")]
#[derive(Clone, Copy)]
struct NativeKernelLayout {
    text_start: u64,
    text_end: u64,
    rodata_start: u64,
    rodata_end: u64,
    data_start: u64,
    data_end: u64,
    guard_start: u64,
    guard_end: u64,
    stack_bottom: u64,
    stack_top: u64,
    double_fault_guard_start: u64,
    double_fault_guard_end: u64,
    double_fault_stack_bottom: u64,
    double_fault_stack_top: u64,
    runtime_guard_start: u64,
    runtime_guard_end: u64,
    runtime_stack_bottom: u64,
    runtime_stack_top: u64,
}

pub struct PagingInfo {
    pub mapped_2mib_leaves: u64,
    pub mapped_4kib_pages: u64,
    pub page_table_frames: u64,
    pub highest_mapped_phys_end: u64,
}

fn align_down_2mib(addr: u64) -> u64 {
    addr & !(PAGE_SIZE_2MIB - 1)
}

fn align_up_4kib(addr: u64) -> Result<u64, &'static str> {
    addr.checked_add(4095)
        .map(|value| value & !4095)
        .ok_or("4KiB alignment overflow")
}

#[cfg(feature = "elf-entry")]
unsafe fn scrub_bootstrap_stack(layout: NativeKernelLayout) -> Result<(), &'static str> {
    if layout.stack_top.checked_sub(layout.stack_bottom) != Some(65536) {
        return Err("native bootstrap stack size is invalid");
    }
    let mut address = layout.stack_bottom;
    while address < layout.stack_top {
        core::ptr::write_volatile(address as *mut u64, 0);
        address = address
            .checked_add(8)
            .ok_or("native bootstrap stack scrub overflow")?;
    }
    address = layout.stack_bottom;
    while address < layout.stack_top {
        if core::ptr::read_volatile(address as *const u64) != 0 {
            return Err("native bootstrap stack scrub verification failed");
        }
        address = address
            .checked_add(8)
            .ok_or("native bootstrap stack scrub overflow")?;
    }
    serial_println!(
        "TUFF-KERNEL: BOOTSTRAP_STACK_SCRUBBED bottom=0x{:x} top=0x{:x} bytes=65536",
        layout.stack_bottom,
        layout.stack_top
    );
    Ok(())
}

#[cfg(feature = "elf-entry")]
#[inline(never)]
unsafe fn linker_symbol_address(symbol: *const u8) -> u64 {
    let mut address = symbol as u64;
    asm!("/* {0} */", inout(reg) address, options(nomem, nostack));
    address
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

fn descriptor_range(desc: &BootMemoryDescriptorV1) -> Result<Option<(u64, u64)>, &'static str> {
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
    if desc.reserved != 0 || desc.phys_start % 4096 != 0 || end % 4096 != 0 {
        return Err("memory descriptor is not 4KiB aligned");
    }
    Ok(Some((desc.phys_start, end)))
}

fn range_covered(
    descriptors: &[BootMemoryDescriptorV1],
    start: u64,
    len: u64,
) -> Result<bool, &'static str> {
    for desc in descriptors {
        descriptor_range(desc)?;
    }
    let mut ranges = [(0, 0); MAX_BOOT_MEMORY_DESCRIPTORS as usize];
    let mut count = 0;
    for desc in descriptors {
        if let Some(range) = descriptor_range(desc)? {
            ranges[count] = range;
            count += 1;
        }
    }
    paging_policy::range_covered(&ranges[..count], start, len)
}

fn ranges_overlap(
    a_start: u64,
    a_len: u64,
    b_start: u64,
    b_len: u64,
) -> Result<bool, &'static str> {
    paging_policy::ranges_overlap(a_start, a_len, b_start, b_len)
}

fn generic_mapping_flags(memory_type: u32) -> u64 {
    let policy_type = match memory_type {
        BOOT_MEMORY_TYPE_LOADER_CODE => paging_policy::GenericMemoryType::LoaderCode,
        BOOT_MEMORY_TYPE_BOOT_SERVICES_CODE => paging_policy::GenericMemoryType::BootServicesCode,
        BOOT_MEMORY_TYPE_RUNTIME_SERVICES_CODE => {
            paging_policy::GenericMemoryType::RuntimeServicesCode
        }
        BOOT_MEMORY_TYPE_MMIO | BOOT_MEMORY_TYPE_MMIO_PORT_SPACE => {
            paging_policy::GenericMemoryType::Mmio
        }
        _ => paging_policy::GenericMemoryType::Other,
    };
    paging_policy::generic_mapping_flags(policy_type)
}

fn nx_capability_supported(max_extended_leaf: u32, feature_edx: u32) -> bool {
    paging_policy::nx_capability_supported(max_extended_leaf, feature_edx)
}

unsafe fn map_one_2mib(
    root: u64,
    addr: u64,
    flags: u64,
    frame_alloc: &mut CanonicalFrameAllocator,
    pt_frames: &mut u64,
    mapped_leaves: &mut u64,
    highest_mapped: &mut u64,
) -> Result<(), &'static str> {
    let pdpt = get_or_allocate_table(root, (addr >> 39) & 0x1ff, frame_alloc, pt_frames)?;
    let pd = get_or_allocate_table(pdpt, (addr >> 30) & 0x1ff, frame_alloc, pt_frames)?;
    let pde_ptr = (pd as *mut u64).add(((addr >> 21) & 0x1ff) as usize);
    let existing = *pde_ptr;
    if existing & PRESENT != 0 && (existing & PHYS_ADDR_MASK) != addr {
        return Err("conflicting 2MiB identity mapping");
    }
    if existing & PRESENT == 0 {
        *mapped_leaves = mapped_leaves
            .checked_add(1)
            .ok_or("mapped leaf count overflow")?;
    }
    *pde_ptr = addr | flags | HUGE_PAGE;
    *highest_mapped =
        (*highest_mapped).max(addr.checked_add(PAGE_SIZE_2MIB).ok_or("mapping overflow")?);
    Ok(())
}

unsafe fn map_one_4kib(
    root: u64,
    addr: u64,
    flags: u64,
    require_existing: bool,
    frame_alloc: &mut CanonicalFrameAllocator,
    pt_frames: &mut u64,
    mapped_pages: &mut u64,
    highest_mapped: &mut u64,
) -> Result<(), &'static str> {
    let pdpt = get_or_allocate_table(root, (addr >> 39) & 0x1ff, frame_alloc, pt_frames)?;
    let pd = get_or_allocate_table(pdpt, (addr >> 30) & 0x1ff, frame_alloc, pt_frames)?;
    let pt = get_or_allocate_table(pd, (addr >> 21) & 0x1ff, frame_alloc, pt_frames)?;
    let pte_ptr = (pt as *mut u64).add(((addr >> 12) & 0x1ff) as usize);
    let existing = *pte_ptr;
    if existing & HUGE_PAGE != 0 {
        return Err("huge page found where 4KiB mapping is required");
    }
    if require_existing && existing & PRESENT == 0 {
        return Err("special range is not covered by a mapped descriptor");
    }
    if existing & PRESENT != 0 && existing & CACHE_DISABLE != 0 && flags & NO_EXECUTE == 0 {
        return Err("kernel image overlaps an MMIO/framebuffer page");
    }
    if existing & PRESENT != 0 && existing & NO_EXECUTE == 0 && flags & CACHE_DISABLE != 0 {
        return Err("framebuffer overlaps an executable kernel page");
    }
    if existing & PRESENT == 0 {
        *mapped_pages = mapped_pages
            .checked_add(1)
            .ok_or("mapped page count overflow")?;
    } else if existing & PHYS_ADDR_MASK != addr {
        return Err("conflicting 4KiB identity mapping");
    }
    let mut effective_flags = flags;
    if existing & CACHE_DISABLE != 0 {
        effective_flags |= CACHE_DISABLE | paging_policy::WRITE_THROUGH | NO_EXECUTE;
    }
    *pte_ptr = addr | effective_flags;
    *highest_mapped = (*highest_mapped).max(addr.checked_add(4096).ok_or("mapping overflow")?);
    Ok(())
}

unsafe fn map_descriptor(
    root: u64,
    start: u64,
    end: u64,
    flags: u64,
    kernel_range: Option<(u64, u64)>,
    framebuffer_range: Option<(u64, u64)>,
    frame_alloc: &mut CanonicalFrameAllocator,
    pt_frames: &mut u64,
    mapped_leaves: &mut u64,
    mapped_pages: &mut u64,
    highest_mapped: &mut u64,
) -> Result<(), &'static str> {
    let mut leaf = align_down_2mib(start);
    while leaf < end {
        let leaf_end = leaf
            .checked_add(PAGE_SIZE_2MIB)
            .ok_or("mapping range overflow")?;
        if paging_policy::leaf_size_for(leaf, start, end, kernel_range, framebuffer_range)
            == paging_policy::LeafSize::TwoMiB
        {
            map_one_2mib(
                root,
                leaf,
                flags,
                frame_alloc,
                pt_frames,
                mapped_leaves,
                highest_mapped,
            )?;
        } else {
            let page_start = start.max(leaf);
            let page_end = end.min(leaf_end);
            let mut page = page_start;
            while page < page_end {
                map_one_4kib(
                    root,
                    page,
                    flags,
                    false,
                    frame_alloc,
                    pt_frames,
                    mapped_pages,
                    highest_mapped,
                )?;
                page = page.checked_add(4096).ok_or("mapping iteration overflow")?;
            }
        }
        leaf = leaf_end;
    }
    Ok(())
}

unsafe fn override_special_range(
    root: u64,
    start: u64,
    end: u64,
    flags: u64,
    missing_error: &'static str,
    frame_alloc: &mut CanonicalFrameAllocator,
    pt_frames: &mut u64,
    mapped_pages: &mut u64,
    highest_mapped: &mut u64,
) -> Result<(), &'static str> {
    let mut page = start;
    while page < end {
        if let Err(error) = map_one_4kib(
            root,
            page,
            flags,
            true,
            frame_alloc,
            pt_frames,
            mapped_pages,
            highest_mapped,
        ) {
            if error == "special range is not covered by a mapped descriptor" {
                return Err(missing_error);
            }
            return Err(error);
        }
        page = page
            .checked_add(4096)
            .ok_or("special range iteration overflow")?;
    }
    Ok(())
}

#[cfg(feature = "elf-entry")]
fn native_kernel_layout(boot_info: &BootInfo) -> Result<NativeKernelLayout, &'static str> {
    let kernel_start = boot_info.kernel_image_addr;
    let kernel_end = boot_info
        .kernel_image_addr
        .checked_add(boot_info.kernel_image_size)
        .ok_or("kernel image range overflow")?;
    let layout = NativeKernelLayout {
        text_start: unsafe { linker_symbol_address(&__text_start as *const u8) },
        text_end: unsafe { linker_symbol_address(&__rodata_start as *const u8) },
        rodata_start: unsafe { linker_symbol_address(&__rodata_start as *const u8) },
        rodata_end: unsafe { linker_symbol_address(&__data_start as *const u8) },
        data_start: unsafe { linker_symbol_address(&__data_start as *const u8) },
        data_end: kernel_end,
        guard_start: unsafe { linker_symbol_address(&__bootstrap_stack_guard_bottom as *const u8) },
        guard_end: unsafe { linker_symbol_address(&__bootstrap_stack_guard_top as *const u8) },
        stack_bottom: unsafe { linker_symbol_address(&__bootstrap_stack_bottom as *const u8) },
        stack_top: unsafe { linker_symbol_address(&__bootstrap_stack_top as *const u8) },
        double_fault_guard_start: unsafe {
            linker_symbol_address(&__double_fault_stack_guard_bottom as *const u8)
        },
        double_fault_guard_end: unsafe {
            linker_symbol_address(&__double_fault_stack_guard_top as *const u8)
        },
        double_fault_stack_bottom: unsafe {
            linker_symbol_address(&__double_fault_stack_bottom as *const u8)
        },
        double_fault_stack_top: unsafe {
            linker_symbol_address(&__double_fault_stack_top as *const u8)
        },
        runtime_guard_start: unsafe {
            linker_symbol_address(&__runtime_stack_guard_bottom as *const u8)
        },
        runtime_guard_end: unsafe {
            linker_symbol_address(&__runtime_stack_guard_top as *const u8)
        },
        runtime_stack_bottom: unsafe {
            linker_symbol_address(&__runtime_stack_bottom as *const u8)
        },
        runtime_stack_top: unsafe { linker_symbol_address(&__runtime_stack_top as *const u8) },
    };
    if layout.text_start != kernel_start {
        return Err("native linker text start does not match kernel start");
    }
    if !(layout.text_start < layout.text_end
        && layout.text_end == layout.rodata_start
        && layout.rodata_start < layout.rodata_end
        && layout.rodata_end == layout.data_start
        && layout.data_start < layout.data_end)
    {
        return Err("native kernel section order is invalid");
    }
    if [
        layout.text_start,
        layout.text_end,
        layout.rodata_start,
        layout.rodata_end,
        layout.data_start,
        layout.data_end,
        layout.guard_start,
        layout.guard_end,
        layout.stack_bottom,
        layout.stack_top,
        layout.double_fault_guard_start,
        layout.double_fault_guard_end,
        layout.double_fault_stack_bottom,
        layout.double_fault_stack_top,
        layout.runtime_guard_start,
        layout.runtime_guard_end,
        layout.runtime_stack_bottom,
        layout.runtime_stack_top,
    ]
    .iter()
    .any(|address| address % 4096 != 0)
    {
        return Err("native kernel section boundary is not 4KiB aligned");
    }
    if layout.guard_end - layout.guard_start != 4096
        || layout.stack_bottom != layout.guard_end
        || layout.stack_top - layout.stack_bottom != 65536
        || layout.guard_start < layout.data_start
        || layout.stack_top > layout.data_end
        || layout.double_fault_guard_end - layout.double_fault_guard_start != 4096
        || layout.double_fault_stack_bottom != layout.double_fault_guard_end
        || layout.double_fault_stack_top - layout.double_fault_stack_bottom != 20480
        || layout.double_fault_guard_start < layout.data_start
        || layout.double_fault_stack_top > layout.data_end
        || layout.guard_start != layout.double_fault_stack_top
        || layout.runtime_guard_end - layout.runtime_guard_start != 4096
        || layout.runtime_stack_bottom != layout.runtime_guard_end
        || layout.runtime_stack_top - layout.runtime_stack_bottom != 65536
        || layout.runtime_guard_start < layout.data_start
        || layout.runtime_stack_top > layout.data_end
        || layout.runtime_guard_start != layout.stack_top
    {
        return Err("native bootstrap stack guard layout is invalid");
    }
    if [
        layout.guard_start,
        layout.guard_end,
        layout.stack_bottom,
        layout.stack_top,
        layout.double_fault_guard_start,
        layout.double_fault_guard_end,
        layout.double_fault_stack_bottom,
        layout.double_fault_stack_top,
        layout.runtime_guard_start,
        layout.runtime_guard_end,
        layout.runtime_stack_bottom,
        layout.runtime_stack_top,
    ]
    .iter()
    .any(|address| address % 4096 != 0)
    {
        return Err("native bootstrap stack boundary is not 4KiB aligned");
    }
    Ok(layout)
}

#[cfg(feature = "elf-entry")]
unsafe fn read_identity_4k_leaf(root: u64, addr: u64) -> Result<u64, &'static str> {
    let pte = read_identity_4k_slot(root, addr)?;
    let value = *pte;
    if value & PRESENT == 0 {
        return Err("kernel page is not mapped with a 4KiB leaf");
    }
    if value & PHYS_ADDR_MASK != addr {
        return Err("kernel page is not identity mapped");
    }
    Ok(value)
}

#[cfg(feature = "elf-entry")]
unsafe fn read_identity_4k_slot(root: u64, addr: u64) -> Result<*mut u64, &'static str> {
    let pml4 = (root as *const u64).add(((addr >> 39) & 0x1ff) as usize);
    let pml4e = *pml4;
    if pml4e & PRESENT == 0 {
        return Err("kernel page is not mapped with a 4KiB leaf");
    }
    let pdpt = (pml4e & PHYS_ADDR_MASK) as *const u64;
    let pdpte = *pdpt.add(((addr >> 30) & 0x1ff) as usize);
    if pdpte & PRESENT == 0 || pdpte & HUGE_PAGE != 0 {
        return Err("kernel page is not mapped with a 4KiB leaf");
    }
    let pd = (pdpte & PHYS_ADDR_MASK) as *const u64;
    let pde = *pd.add(((addr >> 21) & 0x1ff) as usize);
    if pde & PRESENT == 0 || pde & HUGE_PAGE != 0 {
        return Err("kernel page is not mapped with a 4KiB leaf");
    }
    let pt = (pde & PHYS_ADDR_MASK) as *const u64;
    Ok((pt as *mut u64).add(((addr >> 12) & 0x1ff) as usize))
}

#[cfg(feature = "elf-entry")]
unsafe fn verify_native_kernel_wx(
    root: u64,
    layout: NativeKernelLayout,
) -> Result<(u64, u64, u64), &'static str> {
    let guards = [
        NativeGuardRange {
            start: layout.double_fault_guard_start,
            end: layout.double_fault_guard_end,
            kind: NativeGuardKind::DoubleFaultIst,
        },
        NativeGuardRange {
            start: layout.guard_start,
            end: layout.guard_end,
            kind: NativeGuardKind::BootstrapStack,
        },
        NativeGuardRange {
            start: layout.runtime_guard_start,
            end: layout.runtime_guard_end,
            kind: NativeGuardKind::RuntimeStack,
        },
    ];
    let mut text_pages = 0;
    let mut page = layout.text_start;
    while page < layout.text_end {
        let pte = read_identity_4k_leaf(root, page)?;
        if pte & WRITABLE != 0 || pte & NO_EXECUTE != 0 {
            return Err("kernel text page is not RX");
        }
        if paging_policy::writable_executable(pte) {
            return Err("writable executable kernel page detected");
        }
        text_pages += 1;
        page += 4096;
    }

    let mut rodata_pages = 0;
    page = layout.rodata_start;
    while page < layout.rodata_end {
        let pte = read_identity_4k_leaf(root, page)?;
        if pte & WRITABLE != 0 || pte & NO_EXECUTE == 0 {
            return Err("kernel rodata page is not read-only NX");
        }
        if paging_policy::writable_executable(pte) {
            return Err("writable executable kernel page detected");
        }
        rodata_pages += 1;
        page += 4096;
    }

    let mut data_pages = 0;
    page = layout.data_start;
    while page < layout.data_end {
        match paging_policy::native_data_page_kind(
            page,
            layout.data_start,
            layout.data_end,
            &guards,
            layout.stack_bottom,
            layout.stack_top,
        )? {
            NativeDataPageKind::Data => {}
            NativeDataPageKind::Guard(_) | NativeDataPageKind::RetiredBootstrapStack => {
                page += 4096;
                continue;
            }
        }
        let pte = read_identity_4k_leaf(root, page)?;
        if pte & WRITABLE == 0 || pte & NO_EXECUTE == 0 {
            return Err("kernel data page is not RW NX");
        }
        if paging_policy::writable_executable(pte) {
            return Err("writable executable kernel page detected");
        }
        data_pages += 1;
        page += 4096;
    }
    for guard in guards {
        let guard_pte = read_identity_4k_slot(root, guard.start)?;
        if *guard_pte & PRESENT != 0 {
            return Err("native kernel guard page is present");
        }
    }
    let mut page = layout.stack_bottom;
    let mut retired_pages = 0;
    while page < layout.stack_top {
        let retired_pte = read_identity_4k_slot(root, page)?;
        if *retired_pte & PRESENT != 0 {
            return Err("retired bootstrap stack page is present");
        }
        retired_pages += 1;
        page += 4096;
    }
    if retired_pages != 16 {
        return Err("retired bootstrap stack page count is invalid");
    }
    Ok((text_pages, rodata_pages, data_pages))
}

unsafe fn enable_cr0_write_protect() -> Result<(), &'static str> {
    let mut cr0: u64;
    asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
    cr0 |= 1 << 16;
    asm!("mov cr0, {}", in(reg) cr0, options(nomem, nostack));
    asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
    if cr0 & (1 << 16) == 0 {
        return Err("CR0.WP failed to latch");
    }
    Ok(())
}

pub unsafe fn init_paging(boot_info: &BootInfo) -> Result<PagingInfo, &'static str> {
    serial_println!("TUFF-COMMANDER [PAG-OPT]: Initializing dynamic sparse Paging...");
    boot_info.validate_abi()?;
    if !boot_info.memory_map_captured() || boot_info.memory_map_addr == 0 {
        return Err("memory map not captured");
    }
    if boot_info.memory_map_entry_count == 0
        || boot_info.memory_map_entry_count > MAX_BOOT_MEMORY_DESCRIPTORS
    {
        return Err("invalid memory map descriptor count");
    }
    let map_bytes = boot_info
        .memory_map_entry_count
        .checked_mul(BOOT_MEMORY_DESCRIPTOR_V1_SIZE as u64)
        .ok_or("memory map size overflow")?;
    boot_info
        .memory_map_addr
        .checked_add(map_bytes)
        .ok_or("memory map address overflow")?;

    let descriptors = core::slice::from_raw_parts(
        boot_info.memory_map_addr as *const BootMemoryDescriptorV1,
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
    let kernel_page_start = kernel_start & !4095;
    let kernel_page_end = align_up_4kib(kernel_end)?;

    #[cfg(feature = "elf-entry")]
    let native_layout = native_kernel_layout(boot_info)?;
    #[cfg(feature = "elf-entry")]
    serial_println!(
        "TUFF-KERNEL: W^X_LAYOUT text=0x{:x}-0x{:x} rodata=0x{:x}-0x{:x} data=0x{:x}-0x{:x}",
        native_layout.text_start,
        native_layout.text_end,
        native_layout.rodata_start,
        native_layout.rodata_end,
        native_layout.data_start,
        native_layout.data_end
    );

    let rsp: u64;
    asm!("mov {}, rsp", out(reg) rsp);
    if rsp >= IDENTITY_LIMIT || !range_covered(descriptors, rsp, 1)? {
        return Err("current RSP is not covered by the final memory map or identity limit");
    }
    #[cfg(feature = "elf-entry")]
    if rsp < native_layout.runtime_stack_bottom || rsp >= native_layout.runtime_stack_top {
        return Err("current RSP is not inside the native runtime stack");
    }
    scrub_bootstrap_stack(native_layout)?;

    let framebuffer_range = if boot_info.framebuffer_addr != 0 && boot_info.framebuffer_size != 0 {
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
        if range_covered(
            descriptors,
            boot_info.framebuffer_addr,
            boot_info.framebuffer_size,
        )? {
            Some((
                boot_info.framebuffer_addr & !4095,
                align_up_4kib(framebuffer_end)?,
            ))
        } else {
            // Do not create identity mappings for a GOP buffer outside the
            // final UEFI map; such a firmware hole remains unmapped.
            None
        }
    } else {
        None
    };

    enable_nx_bit()?;
    let mut frame_alloc = FRAME_ALLOCATOR.lock();
    let pml4_phys = frame_alloc
        .allocate_frame()
        .ok_or("failed to allocate PML4")?;
    zero_page(pml4_phys);
    let mut mapped_leaves = 0;
    let mut mapped_pages = 0;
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
        let flags = generic_mapping_flags(desc.memory_type);
        map_descriptor(
            pml4_phys,
            start,
            mapped_end,
            flags,
            Some((kernel_page_start, kernel_page_end)),
            framebuffer_range,
            &mut frame_alloc,
            &mut pt_frames,
            &mut mapped_leaves,
            &mut mapped_pages,
            &mut highest_mapped,
        )?;
    }
    #[cfg(feature = "elf-entry")]
    {
        let guards = [
            NativeGuardRange {
                start: native_layout.double_fault_guard_start,
                end: native_layout.double_fault_guard_end,
                kind: NativeGuardKind::DoubleFaultIst,
            },
            NativeGuardRange {
                start: native_layout.guard_start,
                end: native_layout.guard_end,
                kind: NativeGuardKind::BootstrapStack,
            },
            NativeGuardRange {
                start: native_layout.runtime_guard_start,
                end: native_layout.runtime_guard_end,
                kind: NativeGuardKind::RuntimeStack,
            },
        ];
        override_special_range(
            pml4_phys,
            native_layout.text_start,
            native_layout.text_end,
            KERNEL_TEXT,
            "kernel text page is not covered by a mapped descriptor",
            &mut frame_alloc,
            &mut pt_frames,
            &mut mapped_pages,
            &mut highest_mapped,
        )?;
        override_special_range(
            pml4_phys,
            native_layout.rodata_start,
            native_layout.rodata_end,
            KERNEL_RODATA,
            "kernel rodata page is not covered by a mapped descriptor",
            &mut frame_alloc,
            &mut pt_frames,
            &mut mapped_pages,
            &mut highest_mapped,
        )?;
        let mut page = native_layout.data_start;
        let mut retired_bootstrap_pages = 0;
        while page < native_layout.data_end {
            match paging_policy::native_data_page_kind(
                page,
                native_layout.data_start,
                native_layout.data_end,
                &guards,
                native_layout.stack_bottom,
                native_layout.stack_top,
            )? {
                NativeDataPageKind::Data => map_one_4kib(
                    pml4_phys,
                    page,
                    KERNEL_DATA,
                    true,
                    &mut frame_alloc,
                    &mut pt_frames,
                    &mut mapped_pages,
                    &mut highest_mapped,
                )?,
                NativeDataPageKind::Guard(_) => {
                    map_one_4kib(
                        pml4_phys,
                        page,
                        KERNEL_DATA,
                        true,
                        &mut frame_alloc,
                        &mut pt_frames,
                        &mut mapped_pages,
                        &mut highest_mapped,
                    )?;
                    let guard_pte = read_identity_4k_slot(pml4_phys, page)?;
                    if *guard_pte & PRESENT == 0 || *guard_pte & PHYS_ADDR_MASK != page {
                        return Err("native bootstrap stack guard page is not identity mapped");
                    }
                    *guard_pte = 0;
                    mapped_pages = mapped_pages
                        .checked_sub(1)
                        .ok_or("mapped page count underflow")?;
                }
                NativeDataPageKind::RetiredBootstrapStack => {
                    map_one_4kib(
                        pml4_phys,
                        page,
                        KERNEL_DATA,
                        true,
                        &mut frame_alloc,
                        &mut pt_frames,
                        &mut mapped_pages,
                        &mut highest_mapped,
                    )?;
                    let retired_pte = read_identity_4k_slot(pml4_phys, page)?;
                    if *retired_pte & PRESENT == 0 || *retired_pte & PHYS_ADDR_MASK != page {
                        return Err("retired bootstrap stack page is not identity mapped");
                    }
                    *retired_pte = 0;
                    retired_bootstrap_pages += 1;
                    mapped_pages = mapped_pages
                        .checked_sub(1)
                        .ok_or("mapped page count underflow")?;
                }
            }
            page = page
                .checked_add(4096)
                .ok_or("native data range iteration overflow")?;
        }
        if retired_bootstrap_pages != 16 {
            return Err("retired bootstrap stack page count is invalid");
        }
    }
    #[cfg(not(feature = "elf-entry"))]
    override_special_range(
        pml4_phys,
        kernel_page_start,
        kernel_page_end,
        PRESENT | WRITABLE,
        "kernel image page is not covered by a mapped descriptor",
        &mut frame_alloc,
        &mut pt_frames,
        &mut mapped_pages,
        &mut highest_mapped,
    )?;
    if let Some((framebuffer_start, framebuffer_end)) = framebuffer_range {
        override_special_range(
            pml4_phys,
            framebuffer_start,
            framebuffer_end,
            UNCACHEABLE,
            "framebuffer page is not covered by a mapped descriptor",
            &mut frame_alloc,
            &mut pt_frames,
            &mut mapped_pages,
            &mut highest_mapped,
        )?;
    }
    drop(frame_alloc);

    asm!("mov cr3, {}", in(reg) pml4_phys);
    #[cfg(feature = "elf-entry")]
    {
        enable_cr0_write_protect()?;
        serial_println!("TUFF-KERNEL: CR0_WP_ENABLED");
        let (text_pages, rodata_pages, data_pages) =
            verify_native_kernel_wx(pml4_phys, native_layout)?;
        serial_println!(
            "TUFF-KERNEL: W^X_PTES_VERIFIED text_pages={} rodata_pages={} data_pages={}",
            text_pages,
            rodata_pages,
            data_pages
        );
        serial_println!(
            "TUFF-KERNEL: BOOTSTRAP_STACK_GUARD_ACTIVE guard=0x{:x}-0x{:x} stack=0x{:x}-0x{:x}",
            native_layout.guard_start,
            native_layout.guard_end,
            native_layout.stack_bottom,
            native_layout.stack_top
        );
        serial_println!(
            "TUFF-KERNEL: DOUBLE_FAULT_IST_GUARD_ACTIVE guard=0x{:x}-0x{:x} stack=0x{:x}-0x{:x}",
            native_layout.double_fault_guard_start,
            native_layout.double_fault_guard_end,
            native_layout.double_fault_stack_bottom,
            native_layout.double_fault_stack_top
        );
        serial_println!(
            "TUFF-KERNEL: RUNTIME_STACK_GUARD_ACTIVE guard=0x{:x}-0x{:x} stack=0x{:x}-0x{:x}",
            native_layout.runtime_guard_start,
            native_layout.runtime_guard_end,
            native_layout.runtime_stack_bottom,
            native_layout.runtime_stack_top
        );
        serial_println!(
            "TUFF-KERNEL: BOOTSTRAP_STACK_RETIRED guard=0x{:x}-0x{:x} stack=0x{:x}-0x{:x} nonpresent_pages=17",
            native_layout.guard_start,
            native_layout.guard_end,
            native_layout.stack_bottom,
            native_layout.stack_top
        );
        serial_println!(
            "TUFF-KERNEL: W^X_ACTIVE page=4096 text=RX rodata=R+NX data=RW+NX cr0.wp=1."
        );
    }
    serial_println!("=> Paging: sparse mixed 2MiB/4KiB identity map active; generic firmware ranges RW+NX; kernel image temporary executable; MMIO/framebuffer NX+uncacheable.");
    Ok(PagingInfo {
        mapped_2mib_leaves: mapped_leaves,
        mapped_4kib_pages: mapped_pages,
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
