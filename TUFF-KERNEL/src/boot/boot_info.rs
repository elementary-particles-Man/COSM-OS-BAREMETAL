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
}

impl Default for BootInfo {
    fn default() -> Self {
        Self::new()
    }
}
