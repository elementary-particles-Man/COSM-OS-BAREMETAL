use crate::boot::boot_info::BootInfo;
use crate::gpu::contract::{GpuWorkloadClass, GPGPU_ABI_VERSION};

#[derive(Debug, Clone, Copy)]
pub struct GpgpuKernelPolicy {
    pub abi_version: u32,
    pub verified_manifest_present: bool,
    pub tuff_gpgpu_verified: bool,
    pub shader_policy_verified: bool,
    pub allowed_workloads: u32, // Bitmap
    pub gpgpu_enabled: bool,
}

impl GpgpuKernelPolicy {
    pub fn from_boot_info(boot_info: &BootInfo) -> Self {
        let manifest_present = boot_info.verified_manifest_digest_addr != 0
            && boot_info.verified_manifest_digest_len != 0;
        let tuff_gpgpu_verified =
            boot_info.tuff_gpgpu_hash_addr != 0 && boot_info.tuff_gpgpu_hash_len != 0;
        let shader_policy_verified =
            boot_info.shader_policy_hash_addr != 0 && boot_info.shader_policy_hash_len != 0;
        let abi_verified = boot_info.gpgpu_abi_version == GPGPU_ABI_VERSION;
        let workload_policy_present = boot_info.gpgpu_policy_flags != 0;

        let gpgpu_enabled = manifest_present
            && tuff_gpgpu_verified
            && shader_policy_verified
            && abi_verified
            && workload_policy_present;

        // Smoke boot or missing hashes defaults to disabled
        Self {
            abi_version: boot_info.gpgpu_abi_version,
            verified_manifest_present: manifest_present,
            tuff_gpgpu_verified,
            shader_policy_verified,
            allowed_workloads: if gpgpu_enabled {
                boot_info.gpgpu_policy_flags
            } else {
                0
            },
            gpgpu_enabled,
        }
    }

    pub fn allows(&self, workload: GpuWorkloadClass) -> bool {
        if !self.gpgpu_enabled {
            return false;
        }
        let bit = 1 << (workload as u32);
        (self.allowed_workloads & bit) != 0
    }
}
