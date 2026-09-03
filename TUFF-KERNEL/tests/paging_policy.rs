#[path = "../src/memory/paging_policy.rs"]
mod paging_policy;

use paging_policy::{
    generic_mapping_flags, native_data_page_kind, nx_capability_supported, range_covered,
    ranges_overlap, writable_executable, GenericMemoryType, NativeDataPageKind, NativeGuardKind,
    NativeGuardRange, CACHE_DISABLE, KERNEL_DATA, KERNEL_RODATA, KERNEL_TEXT, NO_EXECUTE,
    UNCACHEABLE, WRITABLE, WRITE_THROUGH,
};
use paging_policy::{leaf_size_for, LeafSize, PAGE_SIZE_2MIB};

#[test]
fn generic_loader_code_is_nx() {
    assert_ne!(
        generic_mapping_flags(GenericMemoryType::LoaderCode) & NO_EXECUTE,
        0
    );
}

#[test]
fn generic_boot_services_code_is_nx() {
    assert_ne!(
        generic_mapping_flags(GenericMemoryType::BootServicesCode) & NO_EXECUTE,
        0
    );
}

#[test]
fn generic_runtime_services_code_is_nx() {
    assert_ne!(
        generic_mapping_flags(GenericMemoryType::RuntimeServicesCode) & NO_EXECUTE,
        0
    );
}

#[test]
fn kernel_text_is_rx() {
    assert_eq!(KERNEL_TEXT & NO_EXECUTE, 0);
    assert_eq!(KERNEL_TEXT & WRITABLE, 0);
}

#[test]
fn kernel_rodata_is_readonly_nx() {
    assert_eq!(KERNEL_RODATA & WRITABLE, 0);
    assert_ne!(KERNEL_RODATA & NO_EXECUTE, 0);
}

#[test]
fn kernel_data_is_rw_nx() {
    assert_ne!(KERNEL_DATA & WRITABLE, 0);
    assert_ne!(KERNEL_DATA & NO_EXECUTE, 0);
}

#[test]
fn kernel_policy_has_no_writable_executable_leaf() {
    assert!(!writable_executable(KERNEL_TEXT));
    assert!(!writable_executable(KERNEL_RODATA));
    assert!(!writable_executable(KERNEL_DATA));
}

#[test]
fn mmio_leaf_is_nx_uncacheable() {
    assert_eq!(
        generic_mapping_flags(GenericMemoryType::Mmio)
            & (NO_EXECUTE | CACHE_DISABLE | WRITE_THROUGH),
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

fn native_guards() -> [NativeGuardRange; 3] {
    [
        NativeGuardRange {
            start: 0x11d000,
            end: 0x11e000,
            kind: NativeGuardKind::DoubleFaultIst,
        },
        NativeGuardRange {
            start: 0x121000,
            end: 0x122000,
            kind: NativeGuardKind::BootstrapStack,
        },
        NativeGuardRange {
            start: 0x132000,
            end: 0x133000,
            kind: NativeGuardKind::RuntimeStack,
        },
    ]
}

#[test]
fn native_data_page_before_guards_is_data() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x113000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::Data)
    );
}

#[test]
fn native_double_fault_guard_page_is_guard() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x11d000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::Guard(NativeGuardKind::DoubleFaultIst))
    );
}

#[test]
fn native_data_page_between_guards_is_data() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x11e000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::Data)
    );
}

#[test]
fn native_bootstrap_guard_page_is_guard() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x121000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::Guard(NativeGuardKind::BootstrapStack))
    );
}

#[test]
fn native_runtime_guard_page_is_guard() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x132000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::Guard(NativeGuardKind::RuntimeStack))
    );
}

#[test]
fn native_bootstrap_stack_page_is_retired() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x122000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::RetiredBootstrapStack)
    );
}

#[test]
fn native_bootstrap_stack_last_page_is_retired() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x131000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::RetiredBootstrapStack)
    );
}

#[test]
fn native_bootstrap_stack_wrong_size_is_rejected() {
    let guards = native_guards();
    assert!(
        native_data_page_kind(0x122000, 0x113000, 0x133000, &guards, 0x122000, 0x131000).is_err()
    );
}

#[test]
fn native_bootstrap_stack_must_bridge_bootstrap_and_runtime_guards() {
    let guards = native_guards();
    assert!(
        native_data_page_kind(0x122000, 0x113000, 0x133000, &guards, 0x122000, 0x131000).is_err()
    );
}

#[test]
fn native_data_page_after_guards_is_data() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x133000, 0x113000, 0x134000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::Data)
    );
}

#[test]
fn native_duplicate_runtime_guard_is_rejected() {
    let mut guards = native_guards();
    guards[2].kind = NativeGuardKind::BootstrapStack;
    assert!(
        native_data_page_kind(0x132000, 0x113000, 0x133000, &guards, 0x122000, 0x132000).is_err()
    );
}

#[test]
fn native_three_guard_ranges_are_non_overlapping() {
    let guards = native_guards();
    assert_eq!(
        native_data_page_kind(0x120000, 0x113000, 0x133000, &guards, 0x122000, 0x132000),
        Ok(NativeDataPageKind::Data)
    );
}

#[test]
fn native_data_invalid_guard_layout_is_rejected() {
    let mut guards = native_guards();
    guards[0].end += 4096;
    assert!(
        native_data_page_kind(0x11d000, 0x113000, 0x133000, &guards, 0x122000, 0x132000).is_err()
    );
    guards = native_guards();
    guards[1].kind = NativeGuardKind::DoubleFaultIst;
    assert!(
        native_data_page_kind(0x11d000, 0x113000, 0x133000, &guards, 0x122000, 0x132000).is_err()
    );
}

#[test]
fn native_data_overlapping_guards_are_rejected() {
    let mut guards = native_guards();
    guards[1].start = 0x11d000;
    guards[1].end = 0x11e000;
    assert!(
        native_data_page_kind(0x11d000, 0x113000, 0x133000, &guards, 0x122000, 0x132000).is_err()
    );
}

#[test]
fn kernel_framebuffer_overlap_is_rejected() {
    assert!(ranges_overlap(0x2000, 0x2000, 0x3000, 0x1000).unwrap());
    assert!(!ranges_overlap(0x2000, 0x1000, 0x3000, 0x1000).unwrap());
}

#[test]
fn kernel_image_coverage_failure_is_rejected() {
    let descriptors = [(0x1000, 0x2000)];
    assert!(!range_covered(&descriptors, 0x1000, 0x2000).unwrap());
}

#[test]
fn rsp_coverage_failure_is_rejected() {
    let descriptors = [(0x1000, 0x2000)];
    assert!(!range_covered(&descriptors, 0x3000, 1).unwrap());
}

#[test]
fn nx_unsupported_capability_is_rejected() {
    assert!(!nx_capability_supported(0x8000_0001, 0));
    assert!(!nx_capability_supported(0x8000_0000, 1 << 20));
    assert!(nx_capability_supported(0x8000_0001, 1 << 20));
}

#[test]
fn adjacent_ranges_cover_target() {
    assert!(range_covered(&[(0x1000, 0x2000), (0x2000, 0x4000)], 0x1000, 0x3000).unwrap());
}

#[test]
fn overlapping_ranges_cover_target() {
    assert!(range_covered(&[(0x1000, 0x2800), (0x2000, 0x4000)], 0x1000, 0x3000).unwrap());
}

#[test]
fn one_page_gap_breaks_coverage() {
    assert!(!range_covered(&[(0x1000, 0x2000), (0x3000, 0x4000)], 0x1000, 0x3000).unwrap());
}

#[test]
fn full_aligned_non_special_leaf_selects_2mib() {
    assert_eq!(
        leaf_size_for(0, 0, PAGE_SIZE_2MIB * 2, None, None),
        LeafSize::TwoMiB
    );
}

#[test]
fn descriptor_edge_selects_4kib() {
    assert_eq!(
        leaf_size_for(0, 0x1000, PAGE_SIZE_2MIB, None, None),
        LeafSize::FourKiB
    );
}

#[test]
fn kernel_intersection_selects_4kib() {
    assert_eq!(
        leaf_size_for(0, 0, PAGE_SIZE_2MIB, Some((0x1000, 0x2000)), None),
        LeafSize::FourKiB
    );
}

#[test]
fn framebuffer_intersection_selects_4kib() {
    assert_eq!(
        leaf_size_for(0, 0, PAGE_SIZE_2MIB, None, Some((0x1000, 0x2000))),
        LeafSize::FourKiB
    );
}
