//! Dependency-free paging policy predicates shared by the mapper and host tests.

pub const PRESENT: u64 = 1 << 0;
pub const WRITABLE: u64 = 1 << 1;
pub const NO_EXECUTE: u64 = 1 << 63;
pub const CACHE_DISABLE: u64 = 1 << 4;
pub const WRITE_THROUGH: u64 = 1 << 3;

pub const NORMAL_MEMORY: u64 = PRESENT | WRITABLE | NO_EXECUTE;
pub const UNCACHEABLE: u64 = PRESENT | WRITABLE | CACHE_DISABLE | WRITE_THROUGH | NO_EXECUTE;
pub const KERNEL_TEXT: u64 = PRESENT;

#[derive(Clone, Copy)]
pub enum GenericMemoryType {
    LoaderCode,
    BootServicesCode,
    RuntimeServicesCode,
    Mmio,
    Other,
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

pub fn range_covered<I>(descriptors: I, start: u64, len: u64) -> Result<bool, &'static str>
where
    I: IntoIterator<Item = (u64, u64)>,
{
    let end = start.checked_add(len).ok_or("live range overflow")?;
    Ok(descriptors
        .into_iter()
        .any(|(descriptor_start, descriptor_end)| {
            start >= descriptor_start && end <= descriptor_end
        }))
}

pub fn nx_capability_supported(max_extended_leaf: u32, feature_edx: u32) -> bool {
    max_extended_leaf >= 0x8000_0001 && feature_edx & (1 << 20) != 0
}
