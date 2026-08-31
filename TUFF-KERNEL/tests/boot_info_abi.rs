#![cfg(not(target_os = "uefi"))]

#[path = "../src/boot/boot_info.rs"]
mod boot_info;

use boot_info::*;
use core::mem::{align_of, size_of, MaybeUninit};

fn offset<T>(field: unsafe fn(*const T) -> *const u8) -> usize {
    let value = MaybeUninit::<T>::uninit();
    let base = value.as_ptr() as usize;
    let member = unsafe { field(value.as_ptr()) } as usize;
    member - base
}

#[test]
fn boot_info_v1_size_and_alignment_are_frozen() {
    assert_eq!(size_of::<BootInfo>(), 168);
    assert_eq!(align_of::<BootInfo>(), 8);
}

#[test]
fn boot_info_v1_offsets_are_frozen() {
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).abi_magic) as *const u8 }),
        0
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).abi_version) as *const u8 }),
        8
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).struct_size) as *const u8 }),
        12
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).handoff_flags) as *const u8 }),
        16
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).memory_map_addr) as *const u8 }),
        24
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).memory_map_entry_count) as *const u8
        }),
        32
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).memory_map_entry_size) as *const u8
        }),
        40
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).memory_map_format) as *const u8 }),
        44
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).framebuffer_addr) as *const u8 }),
        48
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).framebuffer_size) as *const u8 }),
        56
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).kernel_cmdline_addr) as *const u8
        }),
        64
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).kernel_cmdline_len) as *const u8
        }),
        72
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).verified_manifest_digest_addr) as *const u8
        }),
        80
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).verified_manifest_digest_len) as *const u8
        }),
        88
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).gpgpu_abi_version) as *const u8 }),
        96
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).gpgpu_policy_flags) as *const u8
        }),
        100
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).gpgpu_policy_hash_addr) as *const u8
        }),
        104
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).gpgpu_policy_hash_len) as *const u8
        }),
        112
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).tuff_gpgpu_hash_addr) as *const u8
        }),
        120
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).tuff_gpgpu_hash_len) as *const u8
        }),
        128
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).shader_policy_hash_addr) as *const u8
        }),
        136
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe {
            core::ptr::addr_of!((*p).shader_policy_hash_len) as *const u8
        }),
        144
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).kernel_image_addr) as *const u8 }),
        152
    );
    assert_eq!(
        offset::<BootInfo>(|p| unsafe { core::ptr::addr_of!((*p).kernel_image_size) as *const u8 }),
        160
    );
}

#[test]
fn boot_memory_descriptor_v1_layout_is_frozen() {
    assert_eq!(size_of::<BootMemoryDescriptorV1>(), 40);
    assert_eq!(align_of::<BootMemoryDescriptorV1>(), 8);
    assert_eq!(
        offset::<BootMemoryDescriptorV1>(|p| unsafe {
            core::ptr::addr_of!((*p).memory_type) as *const u8
        }),
        0
    );
    assert_eq!(
        offset::<BootMemoryDescriptorV1>(|p| unsafe {
            core::ptr::addr_of!((*p).reserved) as *const u8
        }),
        4
    );
    assert_eq!(
        offset::<BootMemoryDescriptorV1>(|p| unsafe {
            core::ptr::addr_of!((*p).phys_start) as *const u8
        }),
        8
    );
    assert_eq!(
        offset::<BootMemoryDescriptorV1>(|p| unsafe {
            core::ptr::addr_of!((*p).virt_start) as *const u8
        }),
        16
    );
    assert_eq!(
        offset::<BootMemoryDescriptorV1>(|p| unsafe {
            core::ptr::addr_of!((*p).page_count) as *const u8
        }),
        24
    );
    assert_eq!(
        offset::<BootMemoryDescriptorV1>(|p| unsafe {
            core::ptr::addr_of!((*p).attributes) as *const u8
        }),
        32
    );
}

#[test]
fn boot_info_new_initializes_v1_header() {
    let info = BootInfo::new();
    assert_eq!(info.abi_magic, BOOT_INFO_MAGIC);
    assert_eq!(info.abi_version, BOOT_INFO_ABI_VERSION);
    assert_eq!(info.struct_size, BOOT_INFO_ABI_V1_SIZE);
    assert_eq!(info.handoff_flags, 0);
    assert_eq!(info.memory_map_entry_size, BOOT_MEMORY_DESCRIPTOR_V1_SIZE);
    assert_eq!(info.memory_map_format, BOOT_MEMORY_MAP_FORMAT_V1);
    assert!(info.validate_abi().is_ok());
}

#[test]
fn boot_info_validate_accepts_new() {
    assert!(BootInfo::new().validate_abi().is_ok());
}

#[test]
fn boot_info_validate_rejects_bad_magic_version_and_size() {
    let mut info = BootInfo::new();
    info.abi_magic = 0;
    assert!(info.validate_abi().is_err());
    info = BootInfo::new();
    info.abi_version = 2;
    assert!(info.validate_abi().is_err());
    info = BootInfo::new();
    info.struct_size = 0;
    assert!(info.validate_abi().is_err());
}

#[test]
fn boot_info_validate_rejects_bad_descriptor_size_and_format() {
    let mut info = BootInfo::new();
    info.memory_map_entry_size = 0;
    assert!(info.validate_abi().is_err());
    info = BootInfo::new();
    info.memory_map_format = 0;
    assert!(info.validate_abi().is_err());
}

#[test]
fn handoff_flag_accessors_require_exact_bits() {
    let mut info = BootInfo::new();
    assert!(!info.boot_services_exited());
    assert!(!info.memory_map_captured());
    info.handoff_flags = BOOT_HANDOFF_FLAG_EXIT_BOOT_SERVICES;
    assert!(info.boot_services_exited());
    assert!(!info.memory_map_captured());
    info.handoff_flags = BOOT_HANDOFF_FLAG_MEMORY_MAP_CAPTURED;
    assert!(!info.boot_services_exited());
    assert!(info.memory_map_captured());
    info.handoff_flags = BOOT_HANDOFF_REQUIRED_FLAGS;
    assert!(info.boot_services_exited());
    assert!(info.memory_map_captured());
}

#[test]
fn boot_memory_descriptor_v1_reserved_zero_is_canonical() {
    let desc = BootMemoryDescriptorV1 {
        memory_type: BOOT_MEMORY_TYPE_CONVENTIONAL,
        reserved: 0,
        phys_start: 0x1000,
        virt_start: 0,
        page_count: 1,
        attributes: 0,
    };
    assert_eq!(desc.reserved, 0);
    assert_eq!(
        BOOT_MEMORY_DESCRIPTOR_V1_SIZE,
        size_of::<BootMemoryDescriptorV1>() as u32
    );
}
