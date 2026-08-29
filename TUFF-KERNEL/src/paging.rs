use core::arch::asm;
use core::arch::x86_64::__cpuid;
use tuff_kernel::boot::boot_info::BootInfo;
use tuff_kernel::memory::early_legacy as memory;

const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const HUGE_PAGE: u64 = 1 << 7;
const NO_EXECUTE: u64 = 1 << 63;
const CACHE_DISABLE: u64 = 1 << 4;
const WRITE_THROUGH: u64 = 1 << 3;
const PHYS_ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;
const HUGE_PAGE_SIZE: u64 = 2 * 1024 * 1024;
const IDENTITY_LIMIT: u64 = 1 << 47;

pub const UNCACHEABLE: u64 = PRESENT | WRITABLE | CACHE_DISABLE | WRITE_THROUGH | NO_EXECUTE;
pub const NORMAL_MEMORY: u64 = PRESENT | WRITABLE | NO_EXECUTE;

unsafe fn zero_page(page: u64) {
    core::ptr::write_bytes(page as *mut u8, 0, 4096);
}

fn align_down_2m(addr: u64) -> u64 {
    addr & !(HUGE_PAGE_SIZE - 1)
}

fn align_up_2m(addr: u64) -> Result<u64, &'static str> {
    addr.checked_add(HUGE_PAGE_SIZE - 1)
        .map(|value| value & !(HUGE_PAGE_SIZE - 1))
        .ok_or("2MiB alignment overflow")
}

unsafe fn child_table(entry: &mut u64) -> Result<*mut u64, &'static str> {
    if *entry & PRESENT != 0 {
        if *entry & HUGE_PAGE != 0 {
            return Err("page-table parent unexpectedly contains a huge page");
        }
        return Ok((*entry & PHYS_ADDR_MASK) as *mut u64);
    }

    let table = memory::allocate_page().ok_or("failed to allocate page-table page")?;
    zero_page(table);
    *entry = table | PRESENT | WRITABLE;
    Ok(table as *mut u64)
}

unsafe fn map_range_2m(
    root: *mut u64,
    start: u64,
    len: u64,
    flags: u64,
) -> Result<(), &'static str> {
    if len == 0 {
        return Ok(());
    }
    let end = start.checked_add(len).ok_or("mapping range overflow")?;
    if end > IDENTITY_LIMIT {
        return Err("mapping range exceeds temporary identity limit");
    }
    let mut addr = align_down_2m(start);
    let end_aligned = align_up_2m(end)?;
    while addr < end_aligned {
        let pml4_index = ((addr >> 39) & 0x1ff) as usize;
        let pdpt_index = ((addr >> 30) & 0x1ff) as usize;
        let pd_index = ((addr >> 21) & 0x1ff) as usize;

        let pdpt = child_table(&mut *root.add(pml4_index))?;
        let pd = child_table(&mut *pdpt.add(pdpt_index))?;
        let leaf = pd.add(pd_index);
        if *leaf & PRESENT != 0 && (*leaf & PHYS_ADDR_MASK) != addr {
            return Err("conflicting 2MiB identity mapping");
        }
        *leaf = addr | HUGE_PAGE | flags;
        addr = addr
            .checked_add(HUGE_PAGE_SIZE)
            .ok_or("mapping iteration overflow")?;
    }
    Ok(())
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
        .ok_or("descriptor size overflow")?;
    let end = desc
        .phys_start
        .checked_add(len)
        .ok_or("descriptor end overflow")?;
    Ok(Some((desc.phys_start, end)))
}

fn range_covered(
    descriptors: &[uefi::table::boot::MemoryDescriptor],
    start: u64,
    len: u64,
) -> Result<bool, &'static str> {
    let end = start.checked_add(len).ok_or("live range overflow")?;
    for desc in descriptors {
        if let Some((desc_start, desc_end)) = descriptor_range(desc)? {
            if start >= desc_start && end <= desc_end {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn ranges_overlap(
    start_a: u64,
    len_a: u64,
    start_b: u64,
    len_b: u64,
) -> Result<bool, &'static str> {
    let end_a = start_a
        .checked_add(len_a)
        .ok_or("first live range overflow")?;
    let end_b = start_b
        .checked_add(len_b)
        .ok_or("second live range overflow")?;
    Ok(start_a < end_b && start_b < end_a)
}

pub unsafe fn init_paging(boot_info: &BootInfo) -> Result<(), &'static str> {
    serial_println!("TUFF-COMMANDER [PAG-OPT]: Initializing sparse identity paging...");

    if !boot_info.memory_map_captured || boot_info.memory_map_addr == 0 {
        return Err("final memory map is missing");
    }
    if boot_info.memory_map_entry_count == 0 || boot_info.memory_map_entry_count > 512 {
        return Err("final memory map descriptor count is invalid");
    }
    let map_bytes = boot_info
        .memory_map_entry_count
        .checked_mul(core::mem::size_of::<uefi::table::boot::MemoryDescriptor>() as u64)
        .ok_or("memory map byte size overflow")?;
    boot_info
        .memory_map_addr
        .checked_add(map_bytes)
        .ok_or("memory map address range overflow")?;

    let descriptors = core::slice::from_raw_parts(
        boot_info.memory_map_addr as *const uefi::table::boot::MemoryDescriptor,
        boot_info.memory_map_entry_count as usize,
    );
    let kernel_start = boot_info.kernel_image_addr;
    let kernel_len = boot_info.kernel_image_size;
    if kernel_start == 0 || kernel_len == 0 {
        return Err("kernel image range is missing");
    }
    let kernel_end = kernel_start
        .checked_add(kernel_len)
        .ok_or("kernel image range overflow")?;
    if kernel_end > IDENTITY_LIMIT || !range_covered(descriptors, kernel_start, kernel_len)? {
        return Err("kernel image is outside the final memory map or identity limit");
    }

    let rsp: u64;
    asm!("mov {}, rsp", out(reg) rsp);
    if rsp >= IDENTITY_LIMIT || !range_covered(descriptors, rsp, 1)? {
        return Err("current stack is outside the final memory map or identity limit");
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
            return Err("kernel image and framebuffer ranges overlap or exceed identity limit");
        }
    }

    enable_nx_bit()?;
    let pml4_phys = memory::allocate_page().ok_or("failed to allocate PML4")?;
    zero_page(pml4_phys);
    let root = pml4_phys as *mut u64;

    // Deterministic order: final UEFI descriptors, kernel remap, framebuffer remap.
    for desc in descriptors {
        let Some((start, end)) = descriptor_range(desc)? else {
            continue;
        };
        if start >= IDENTITY_LIMIT {
            continue;
        }
        let mapped_end = core::cmp::min(end, IDENTITY_LIMIT);
        let flags = match desc.ty {
            uefi::table::boot::MemoryType::MMIO
            | uefi::table::boot::MemoryType::MMIO_PORT_SPACE => UNCACHEABLE,
            _ => NORMAL_MEMORY,
        };
        map_range_2m(
            root,
            start,
            mapped_end
                .checked_sub(start)
                .ok_or("descriptor clipping underflow")?,
            flags,
        )?;
    }
    map_range_2m(root, kernel_start, kernel_len, PRESENT | WRITABLE)?;
    if boot_info.framebuffer_addr != 0 && boot_info.framebuffer_size != 0 {
        map_range_2m(
            root,
            boot_info.framebuffer_addr,
            boot_info.framebuffer_size,
            UNCACHEABLE,
        )?;
    }

    asm!("mov cr3, {}", in(reg) pml4_phys);
    serial_println!("=> Paging: sparse 2MiB identity map active for final UEFI ranges; kernel image temporarily coarse-RWX; NX enabled for non-code ranges.");
    Ok(())
}

unsafe fn enable_nx_bit() -> Result<(), &'static str> {
    if __cpuid(0x8000_0000).eax < 0x8000_0001 {
        return Err("CPU does not expose extended feature leaf");
    }
    if (__cpuid(0x8000_0001).edx & (1 << 20)) == 0 {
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
