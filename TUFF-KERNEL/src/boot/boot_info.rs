/// Kernel-owned normalized boot memory descriptor ABI v1.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootMemoryDescriptorV1 {
    pub memory_type: u32,
    pub reserved: u32,
    pub phys_start: u64,
    pub virt_start: u64,
    pub page_count: u64,
    pub attributes: u64,
}

pub const BOOT_MEMORY_DESCRIPTOR_V1_SIZE: u32 = 40;
pub const BOOT_MEMORY_MAP_FORMAT_V1: u32 = 1;
pub const BOOT_MEMORY_TYPE_RESERVED: u32 = 0;
pub const BOOT_MEMORY_TYPE_LOADER_CODE: u32 = 1;
pub const BOOT_MEMORY_TYPE_LOADER_DATA: u32 = 2;
pub const BOOT_MEMORY_TYPE_BOOT_SERVICES_CODE: u32 = 3;
pub const BOOT_MEMORY_TYPE_BOOT_SERVICES_DATA: u32 = 4;
pub const BOOT_MEMORY_TYPE_RUNTIME_SERVICES_CODE: u32 = 5;
pub const BOOT_MEMORY_TYPE_RUNTIME_SERVICES_DATA: u32 = 6;
pub const BOOT_MEMORY_TYPE_CONVENTIONAL: u32 = 7;
pub const BOOT_MEMORY_TYPE_UNUSABLE: u32 = 8;
pub const BOOT_MEMORY_TYPE_ACPI_RECLAIM: u32 = 9;
pub const BOOT_MEMORY_TYPE_ACPI_NON_VOLATILE: u32 = 10;
pub const BOOT_MEMORY_TYPE_MMIO: u32 = 11;
pub const BOOT_MEMORY_TYPE_MMIO_PORT_SPACE: u32 = 12;
pub const BOOT_MEMORY_TYPE_PAL_CODE: u32 = 13;
pub const BOOT_MEMORY_TYPE_PERSISTENT_MEMORY: u32 = 14;

pub const BOOT_INFO_MAGIC: u64 = 0x5455_4646_424F_4F54;
pub const BOOT_INFO_ABI_VERSION: u32 = 1;
pub const BOOT_INFO_ABI_V1_SIZE: u32 = 168;
pub const BOOT_HANDOFF_FLAG_EXIT_BOOT_SERVICES: u64 = 1u64 << 0;
pub const BOOT_HANDOFF_FLAG_MEMORY_MAP_CAPTURED: u64 = 1u64 << 1;
pub const BOOT_HANDOFF_REQUIRED_FLAGS: u64 =
    BOOT_HANDOFF_FLAG_EXIT_BOOT_SERVICES | BOOT_HANDOFF_FLAG_MEMORY_MAP_CAPTURED;
pub const MAX_BOOT_MEMORY_DESCRIPTORS: u64 = 1024;

/// UEFI loader to kernel handoff ABI v1.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootInfo {
    pub abi_magic: u64,
    pub abi_version: u32,
    pub struct_size: u32,
    pub handoff_flags: u64,
    pub memory_map_addr: u64,
    pub memory_map_entry_count: u64,
    pub memory_map_entry_size: u32,
    pub memory_map_format: u32,
    pub framebuffer_addr: u64,
    pub framebuffer_size: u64,
    pub kernel_cmdline_addr: u64,
    pub kernel_cmdline_len: u64,
    pub verified_manifest_digest_addr: u64,
    pub verified_manifest_digest_len: u64,
    pub gpgpu_abi_version: u32,
    pub gpgpu_policy_flags: u32,
    pub gpgpu_policy_hash_addr: u64,
    pub gpgpu_policy_hash_len: u64,
    pub tuff_gpgpu_hash_addr: u64,
    pub tuff_gpgpu_hash_len: u64,
    pub shader_policy_hash_addr: u64,
    pub shader_policy_hash_len: u64,
    pub kernel_image_addr: u64,
    pub kernel_image_size: u64,
}

impl BootInfo {
    pub const fn new() -> Self {
        Self {
            abi_magic: BOOT_INFO_MAGIC,
            abi_version: BOOT_INFO_ABI_VERSION,
            struct_size: BOOT_INFO_ABI_V1_SIZE,
            handoff_flags: 0,
            memory_map_addr: 0,
            memory_map_entry_count: 0,
            memory_map_entry_size: BOOT_MEMORY_DESCRIPTOR_V1_SIZE,
            memory_map_format: BOOT_MEMORY_MAP_FORMAT_V1,
            framebuffer_addr: 0,
            framebuffer_size: 0,
            kernel_cmdline_addr: 0,
            kernel_cmdline_len: 0,
            verified_manifest_digest_addr: 0,
            verified_manifest_digest_len: 0,
            gpgpu_abi_version: 0,
            gpgpu_policy_flags: 0,
            gpgpu_policy_hash_addr: 0,
            gpgpu_policy_hash_len: 0,
            tuff_gpgpu_hash_addr: 0,
            tuff_gpgpu_hash_len: 0,
            shader_policy_hash_addr: 0,
            shader_policy_hash_len: 0,
            kernel_image_addr: 0,
            kernel_image_size: 0,
        }
    }

    pub fn validate_abi(&self) -> Result<(), &'static str> {
        if self.abi_magic != BOOT_INFO_MAGIC {
            return Err("invalid BootInfo magic");
        }
        if self.abi_version != BOOT_INFO_ABI_VERSION {
            return Err("unsupported BootInfo ABI version");
        }
        if self.struct_size != BOOT_INFO_ABI_V1_SIZE {
            return Err("invalid BootInfo struct size");
        }
        if self.memory_map_entry_size != BOOT_MEMORY_DESCRIPTOR_V1_SIZE {
            return Err("invalid boot memory descriptor size");
        }
        if self.memory_map_format != BOOT_MEMORY_MAP_FORMAT_V1 {
            return Err("unsupported boot memory map format");
        }
        Ok(())
    }

    pub const fn boot_services_exited(&self) -> bool {
        self.handoff_flags & BOOT_HANDOFF_FLAG_EXIT_BOOT_SERVICES != 0
    }

    pub const fn memory_map_captured(&self) -> bool {
        self.handoff_flags & BOOT_HANDOFF_FLAG_MEMORY_MAP_CAPTURED != 0
    }
}

impl Default for BootInfo {
    fn default() -> Self {
        Self::new()
    }
}
