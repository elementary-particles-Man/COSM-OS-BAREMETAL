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
pub enum NativeDataPageKind {
    Data,
    Guard,
}

pub fn native_data_page_kind(
    page: u64,
    data_start: u64,
    data_end: u64,
    guard_start: u64,
    guard_end: u64,
) -> Result<NativeDataPageKind, &'static str> {
    if [page, data_start, data_end, guard_start, guard_end]
        .iter()
        .any(|address| address % PAGE_SIZE_4KIB != 0)
    {
        return Err("native data page boundary is not 4KiB aligned");
    }
    if data_start >= data_end {
        return Err("native data range is invalid");
    }
    if guard_end.checked_sub(guard_start) != Some(PAGE_SIZE_4KIB) {
        return Err("native guard range is not one 4KiB page");
    }
    if data_start > guard_start || guard_end > data_end {
        return Err("native guard range is outside data range");
    }
    if page < data_start || page >= data_end {
        return Err("native data page is outside data range");
    }
    if page >= guard_start && page < guard_end {
        Ok(NativeDataPageKind::Guard)
    } else {
        Ok(NativeDataPageKind::Data)
    }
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
