//! Dependency-free paging policy predicates shared by the mapper and host tests.

pub const PRESENT: u64 = 1 << 0;
pub const WRITABLE: u64 = 1 << 1;
pub const NO_EXECUTE: u64 = 1 << 63;
pub const CACHE_DISABLE: u64 = 1 << 4;
pub const WRITE_THROUGH: u64 = 1 << 3;

pub const NORMAL_MEMORY: u64 = PRESENT | WRITABLE | NO_EXECUTE;
pub const UNCACHEABLE: u64 = PRESENT | WRITABLE | CACHE_DISABLE | WRITE_THROUGH | NO_EXECUTE;
pub const KERNEL_TEXT: u64 = PRESENT;
pub const KERNEL_RODATA: u64 = PRESENT | NO_EXECUTE;
pub const KERNEL_DATA: u64 = PRESENT | WRITABLE | NO_EXECUTE;
pub const PAGE_SIZE_4KIB: u64 = 4096;
pub const PAGE_SIZE_2MIB: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeGuardKind {
    BootstrapStack,
    DoubleFaultIst,
    RuntimeStack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeDataPageKind {
    Data,
    Guard(NativeGuardKind),
    RetiredBootstrapStack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeGuardRange {
    pub start: u64,
    pub end: u64,
    pub kind: NativeGuardKind,
}

pub fn native_data_page_kind(
    page: u64,
    data_start: u64,
    data_end: u64,
    guards: &[NativeGuardRange],
    bootstrap_stack_start: u64,
    bootstrap_stack_end: u64,
) -> Result<NativeDataPageKind, &'static str> {
    if [
        page,
        data_start,
        data_end,
        bootstrap_stack_start,
        bootstrap_stack_end,
    ]
    .iter()
    .any(|address| address % PAGE_SIZE_4KIB != 0)
    {
        return Err("native data page boundary is not 4KiB aligned");
    }
    if data_start >= data_end {
        return Err("native data range is invalid");
    }
    if bootstrap_stack_end.checked_sub(bootstrap_stack_start) != Some(65536) {
        return Err("native bootstrap stack range is not 64KiB");
    }
    if data_start > bootstrap_stack_start || bootstrap_stack_end > data_end {
        return Err("native bootstrap stack is outside data range");
    }
    if guards.len() != 3 {
        return Err("native data requires exactly three guard ranges");
    }
    let mut bootstrap = false;
    let mut double_fault = false;
    let mut runtime = false;
    let mut bootstrap_guard = None;
    let mut runtime_guard = None;
    for guard in guards {
        if guard.start % PAGE_SIZE_4KIB != 0 || guard.end % PAGE_SIZE_4KIB != 0 {
            return Err("native guard boundary is not 4KiB aligned");
        }
        if guard.end.checked_sub(guard.start) != Some(PAGE_SIZE_4KIB) {
            return Err("native guard range is not one 4KiB page");
        }
        if data_start > guard.start || guard.end > data_end {
            return Err("native guard range is outside data range");
        }
        match guard.kind {
            NativeGuardKind::BootstrapStack if bootstrap => {
                return Err("duplicate native bootstrap guard kind")
            }
            NativeGuardKind::BootstrapStack => {
                bootstrap = true;
                bootstrap_guard = Some(*guard);
            }
            NativeGuardKind::DoubleFaultIst if double_fault => {
                return Err("duplicate native double-fault guard kind")
            }
            NativeGuardKind::DoubleFaultIst => double_fault = true,
            NativeGuardKind::RuntimeStack if runtime => {
                return Err("duplicate native runtime guard kind")
            }
            NativeGuardKind::RuntimeStack => {
                runtime = true;
                runtime_guard = Some(*guard);
            }
        }
    }
    if !bootstrap || !double_fault || !runtime {
        return Err("native data is missing a guard kind");
    }
    for (index, left) in guards.iter().enumerate() {
        for right in guards.iter().skip(index + 1) {
            if left.start < right.end && right.start < left.end {
                return Err("native guard ranges overlap");
            }
        }
    }
    if page < data_start || page >= data_end {
        return Err("native data page is outside data range");
    }
    let bootstrap_guard = bootstrap_guard.ok_or("native bootstrap guard is missing")?;
    let runtime_guard = runtime_guard.ok_or("native runtime guard is missing")?;
    if bootstrap_guard.end != bootstrap_stack_start {
        return Err("native bootstrap guard does not precede stack");
    }
    if bootstrap_stack_end != runtime_guard.start {
        return Err("native bootstrap stack does not bridge guards");
    }
    if page >= bootstrap_stack_start && page < bootstrap_stack_end {
        return Ok(NativeDataPageKind::RetiredBootstrapStack);
    }
    for guard in guards {
        if page >= guard.start && page < guard.end {
            return Ok(NativeDataPageKind::Guard(guard.kind));
        }
    }
    Ok(NativeDataPageKind::Data)
}

#[derive(Clone, Copy)]
pub enum GenericMemoryType {
    LoaderCode,
    BootServicesCode,
    RuntimeServicesCode,
    Mmio,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafSize {
    FourKiB,
    TwoMiB,
}

pub fn generic_mapping_flags(memory_type: GenericMemoryType) -> u64 {
    match memory_type {
        GenericMemoryType::Mmio => UNCACHEABLE,
        GenericMemoryType::LoaderCode
        | GenericMemoryType::BootServicesCode
        | GenericMemoryType::RuntimeServicesCode
        | GenericMemoryType::Other => NORMAL_MEMORY,
    }
}

pub fn ranges_overlap(
    a_start: u64,
    a_len: u64,
    b_start: u64,
    b_len: u64,
) -> Result<bool, &'static str> {
    let a_end = a_start.checked_add(a_len).ok_or("first range overflow")?;
    let b_end = b_start.checked_add(b_len).ok_or("second range overflow")?;
    Ok(a_start < b_end && b_start < a_end)
}

pub fn range_covered(
    descriptors: &[(u64, u64)],
    start: u64,
    len: u64,
) -> Result<bool, &'static str> {
    let end = start.checked_add(len).ok_or("live range overflow")?;
    let mut cursor = start;
    while cursor < end {
        let mut next = cursor;
        for &(descriptor_start, descriptor_end) in descriptors {
            if descriptor_start <= cursor && cursor < descriptor_end {
                next = next.max(descriptor_end.min(end));
            }
        }
        if next == cursor {
            return Ok(false);
        }
        cursor = next;
    }
    Ok(true)
}

pub fn leaf_size_for(
    leaf_start: u64,
    descriptor_start: u64,
    descriptor_end: u64,
    kernel_range: Option<(u64, u64)>,
    framebuffer_range: Option<(u64, u64)>,
) -> LeafSize {
    let leaf_end = leaf_start.saturating_add(PAGE_SIZE_2MIB);
    let special = |range: Option<(u64, u64)>| {
        range.is_some_and(|(start, end)| start < leaf_end && leaf_start < end)
    };
    if leaf_start % PAGE_SIZE_2MIB == 0
        && descriptor_start <= leaf_start
        && leaf_end <= descriptor_end
        && !special(kernel_range)
        && !special(framebuffer_range)
    {
        LeafSize::TwoMiB
    } else {
        LeafSize::FourKiB
    }
}

pub fn nx_capability_supported(max_extended_leaf: u32, feature_edx: u32) -> bool {
    max_extended_leaf >= 0x8000_0001 && feature_edx & (1 << 20) != 0
}

pub fn writable_executable(flags: u64) -> bool {
    flags & WRITABLE != 0 && flags & NO_EXECUTE == 0
}
