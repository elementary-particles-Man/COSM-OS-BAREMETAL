#![cfg(not(target_os = "uefi"))]

mod boot_info {
    include!("../src/boot/boot_info.rs");
}

use boot_info::{BootInfo, MAX_BOOT_MEMORY_DESCRIPTORS, UEFI_MEMORY_DESCRIPTOR_SIZE};

fn valid() -> BootInfo {
    let mut info = BootInfo::new();
    info.boot_services_exited = true;
    info.memory_map_captured = true;
    info.memory_map_addr = 0x1000;
    info.memory_map_entry_count = 1;
    info.kernel_image_addr = 0x20_0000;
    info.kernel_image_size = 0x10_000;
    info
}

#[test]
fn valid_boot_info_is_accepted() {
    assert_eq!(valid().validate_runtime(), Ok(()));
}

#[test]
fn boot_services_and_memory_map_flags_are_required() {
    let mut info = valid();
    info.boot_services_exited = false;
    assert_eq!(
        info.validate_runtime(),
        Err("boot_services_exited is false")
    );
    let mut info = valid();
    info.memory_map_captured = false;
    assert_eq!(info.validate_runtime(), Err("memory_map_captured is false"));
}

#[test]
fn memory_map_bounds_are_checked() {
    let mut info = valid();
    info.memory_map_addr = 0;
    assert_eq!(info.validate_runtime(), Err("memory_map_addr is 0"));
    let mut info = valid();
    info.memory_map_entry_count = 0;
    assert_eq!(info.validate_runtime(), Err("memory_map_entry_count is 0"));
    let mut info = valid();
    info.memory_map_entry_count = MAX_BOOT_MEMORY_DESCRIPTORS;
    assert_eq!(info.validate_runtime(), Ok(()));
    let mut info = valid();
    info.memory_map_entry_count = MAX_BOOT_MEMORY_DESCRIPTORS + 1;
    assert_eq!(
        info.validate_runtime(),
        Err("memory_map_entry_count exceeds limit")
    );
    let mut info = valid();
    info.memory_map_addr = u64::MAX - UEFI_MEMORY_DESCRIPTOR_SIZE + 2;
    assert_eq!(
        info.validate_runtime(),
        Err("memory map address space overflow")
    );
}

#[test]
fn kernel_image_bounds_are_checked() {
    let mut info = valid();
    info.kernel_image_addr = 0;
    assert_eq!(info.validate_runtime(), Err("invalid kernel image bounds"));
    let mut info = valid();
    info.kernel_image_size = 0;
    assert_eq!(info.validate_runtime(), Err("invalid kernel image bounds"));
    let mut info = valid();
    info.kernel_image_addr = u64::MAX - 3;
    info.kernel_image_size = 4;
    assert_eq!(
        info.validate_runtime(),
        Err("kernel image address space overflow")
    );
}

#[test]
fn framebuffer_is_optional_but_consistent_when_present() {
    assert_eq!(valid().validate_runtime(), Ok(()));
    let mut info = valid();
    info.framebuffer_addr = 0x8000;
    assert_eq!(
        info.validate_runtime(),
        Err("incomplete framebuffer bounds")
    );
    let mut info = valid();
    info.framebuffer_size = 0x1000;
    assert_eq!(
        info.validate_runtime(),
        Err("incomplete framebuffer bounds")
    );
    let mut info = valid();
    info.framebuffer_addr = u64::MAX - 3;
    info.framebuffer_size = 4;
    assert_eq!(
        info.validate_runtime(),
        Err("framebuffer address space overflow")
    );
    let mut info = valid();
    info.framebuffer_addr = 0x8000;
    info.framebuffer_size = 0x1000;
    assert_eq!(info.validate_runtime(), Ok(()));
}
