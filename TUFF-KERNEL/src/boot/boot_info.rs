/// UEFI ローダーから渡される起動情報構造体
#[repr(C)]
#[derive(Debug)]
pub struct BootInfo {
    /// ExitBootServices後にkernel-owned copyとして確定したfinal UEFI memory map
    pub memory_map_addr: u64,
    /// UEFI memory map descriptor entry count (not byte size).
    pub memory_map_entry_count: u64,
    /// Linear framebuffer physical address. Zero means serial-only logging.
    pub framebuffer_addr: u64,
    /// Linear framebuffer byte size.
    pub framebuffer_size: u64,
    /// Optional kernel command line pointer. Zero means no command line.
    pub kernel_cmdline_addr: u64,
    /// Verified PC manifest digest address.
    pub verified_manifest_digest_addr: u64,
    /// Verified PC manifest digest length.
    pub verified_manifest_digest_len: u64,
    /// GPGPU ABI version.
    pub gpgpu_abi_version: u32,
    /// GPGPU allowed workload policy bitmap. Zero disables the kernel boundary.
    pub gpgpu_policy_flags: u32,
    /// GPGPU policy hash address.
    pub gpgpu_policy_hash_addr: u64,
    /// GPGPU policy hash length.
    pub gpgpu_policy_hash_len: u64,
    /// tuff-gpgpu package hash address.
    pub tuff_gpgpu_hash_addr: u64,
    /// tuff-gpgpu package hash length.
    pub tuff_gpgpu_hash_len: u64,
    /// Shader policy hash address.
    pub shader_policy_hash_addr: u64,
    /// Shader policy hash length.
    pub shader_policy_hash_len: u64,
    /// Whether the UEFI exit boot services call has been completed.
    pub boot_services_exited: bool,
    /// Whether the UEFI memory map has been captured.
    pub memory_map_captured: bool,
    /// Kernel image loaded base address
    pub kernel_image_addr: u64,
    /// Kernel image size in bytes
    pub kernel_image_size: u64,
}

pub const MAX_BOOT_MEMORY_DESCRIPTORS: u64 = 1024;
pub const UEFI_MEMORY_DESCRIPTOR_SIZE: u64 = 40;

impl BootInfo {
    pub const fn new() -> Self {
        Self {
            memory_map_addr: 0,
            memory_map_entry_count: 0,
            framebuffer_addr: 0,
            framebuffer_size: 0,
            kernel_cmdline_addr: 0,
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
            boot_services_exited: false,
            memory_map_captured: false,
            kernel_image_addr: 0,
            kernel_image_size: 0,
        }
    }

    pub fn validate_runtime(&self) -> Result<(), &'static str> {
        if !self.boot_services_exited {
            return Err("boot_services_exited is false");
        }
        if !self.memory_map_captured {
            return Err("memory_map_captured is false");
        }
        if self.memory_map_addr == 0 {
            return Err("memory_map_addr is 0");
        }
        if self.memory_map_entry_count == 0 {
            return Err("memory_map_entry_count is 0");
        }
        if self.memory_map_entry_count > MAX_BOOT_MEMORY_DESCRIPTORS {
            return Err("memory_map_entry_count exceeds limit");
        }
        let map_byte_size = self
            .memory_map_entry_count
            .checked_mul(UEFI_MEMORY_DESCRIPTOR_SIZE)
            .ok_or("memory map size overflow")?;
        self.memory_map_addr
            .checked_add(map_byte_size)
            .ok_or("memory map address space overflow")?;

        if self.kernel_image_addr == 0 || self.kernel_image_size == 0 {
            return Err("invalid kernel image bounds");
        }
        self.kernel_image_addr
            .checked_add(self.kernel_image_size)
            .ok_or("kernel image address space overflow")?;

        match (self.framebuffer_addr, self.framebuffer_size) {
            (0, 0) => {}
            (0, _) | (_, 0) => return Err("incomplete framebuffer bounds"),
            (addr, size) => {
                addr.checked_add(size)
                    .ok_or("framebuffer address space overflow")?;
            }
        }

        Ok(())
    }
}

impl Default for BootInfo {
    fn default() -> Self {
        Self::new()
    }
}
