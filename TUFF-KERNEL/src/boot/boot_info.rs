/// UEFI ローダーから渡される起動情報構造体
#[repr(C)]
#[derive(Debug)]
pub struct BootInfo {
    /// UEFI memory map physical address. Zero means smoke-boot only.
    pub memory_map_addr: u64,
    /// UEFI memory map byte size.
    pub memory_map_size: u64,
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
}
