use lazy_static::lazy_static;
use x86_64::structures::gdt::{Descriptor, GlobalDescriptorTable, SegmentSelector};
use x86_64::structures::tss::TaskStateSegment;
use x86_64::VirtAddr;

pub const DOUBLE_FAULT_IST_INDEX: u16 = 0;
const DOUBLE_FAULT_STACK_SIZE: u64 = 5 * 4096;

extern "C" {
    static __double_fault_stack_guard_bottom: u8;
    static __double_fault_stack_guard_top: u8;
    static __double_fault_stack_bottom: u8;
    static __double_fault_stack_top: u8;
}

#[inline(never)]
unsafe fn linker_symbol_address(symbol: *const u8) -> u64 {
    let mut address = symbol as u64;
    core::arch::asm!("/* {0} */", inout(reg) address, options(nomem, nostack));
    address
}

#[derive(Debug, Clone, Copy)]
pub struct DoubleFaultIstInfo {
    pub guard_start: u64,
    pub guard_end: u64,
    pub stack_bottom: u64,
    pub stack_top: u64,
    pub ist_top: u64,
}

fn double_fault_stack_layout() -> Result<DoubleFaultIstInfo, &'static str> {
    let guard_start =
        unsafe { linker_symbol_address(&__double_fault_stack_guard_bottom as *const u8) };
    let guard_end = unsafe { linker_symbol_address(&__double_fault_stack_guard_top as *const u8) };
    let stack_bottom = unsafe { linker_symbol_address(&__double_fault_stack_bottom as *const u8) };
    let stack_top = unsafe { linker_symbol_address(&__double_fault_stack_top as *const u8) };
    if guard_end.checked_sub(guard_start) != Some(4096)
        || stack_top.checked_sub(stack_bottom) != Some(DOUBLE_FAULT_STACK_SIZE)
        || guard_end != stack_bottom
        || !(guard_start < guard_end && guard_end == stack_bottom && stack_bottom < stack_top)
        || [guard_start, guard_end, stack_bottom, stack_top]
            .iter()
            .any(|address| address % 4096 != 0)
    {
        return Err("double-fault IST linker layout is invalid");
    }
    Ok(DoubleFaultIstInfo {
        guard_start,
        guard_end,
        stack_bottom,
        stack_top,
        ist_top: stack_top,
    })
}

lazy_static! {
    static ref TSS: TaskStateSegment = {
        let mut tss = TaskStateSegment::new();
        let stack_top = unsafe { linker_symbol_address(&__double_fault_stack_top as *const u8) };
        tss.interrupt_stack_table[DOUBLE_FAULT_IST_INDEX as usize] = VirtAddr::new(stack_top);
        tss
    };
}

lazy_static! {
    static ref GDT: (GlobalDescriptorTable, Selectors) = {
        let mut gdt = GlobalDescriptorTable::new();
        let code_selector = gdt.add_entry(Descriptor::kernel_code_segment());
        let data_selector = gdt.add_entry(Descriptor::kernel_data_segment());
        let tss_selector = gdt.add_entry(Descriptor::tss_segment(&TSS));
        (
            gdt,
            Selectors {
                code_selector,
                data_selector,
                tss_selector,
            },
        )
    };
}

pub struct Selectors {
    pub code_selector: SegmentSelector,
    pub data_selector: SegmentSelector,
    pub tss_selector: SegmentSelector,
}

pub fn init() -> Result<DoubleFaultIstInfo, &'static str> {
    use x86_64::instructions::segmentation::{Segment, CS, DS, ES, FS, GS, SS};
    use x86_64::instructions::tables::load_tss;

    let info = double_fault_stack_layout()?;
    if TSS.interrupt_stack_table[DOUBLE_FAULT_IST_INDEX as usize].as_u64() != info.stack_top {
        return Err("double-fault IST does not match linker stack top");
    }
    GDT.0.load();
    unsafe {
        CS::set_reg(GDT.1.code_selector);
        SS::set_reg(GDT.1.data_selector);
        DS::set_reg(GDT.1.data_selector);
        ES::set_reg(GDT.1.data_selector);
        FS::set_reg(GDT.1.data_selector);
        GS::set_reg(GDT.1.data_selector);
        load_tss(GDT.1.tss_selector);
    }
    Ok(info)
}
