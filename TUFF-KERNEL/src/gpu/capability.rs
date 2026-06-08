use crate::gpu::policy::GpgpuKernelPolicy;

/// GPU 境界/ケーパビリティ記述子
#[derive(Debug)]
pub struct GpuCapability {
    pub runtime_vulkan_api_allowed: bool,
    pub vendor_id: u16,
    pub device_id: u16,
    pub memory_size_mb: u32,
    pub demo_write_enabled: bool,
}

pub const ENABLE_GPU_DEMO_WRITE: bool = false;

pub fn discover_with_policy(policy: &GpgpuKernelPolicy) -> GpuCapability {
    // PCIe バススキャンを介した GPU 検出 (Phase 1 スタブ)
    // Vulkan はカーネルネイティブではなく、ユーザー空間/ランタイムの API として設計する
    GpuCapability {
        runtime_vulkan_api_allowed: policy.gpgpu_enabled,
        vendor_id: 0,
        device_id: 0,
        memory_size_mb: 0,
        demo_write_enabled: ENABLE_GPU_DEMO_WRITE,
    }
}

pub fn discover_boundary_only() -> GpuCapability {
    GpuCapability {
        runtime_vulkan_api_allowed: false,
        vendor_id: 0,
        device_id: 0,
        memory_size_mb: 0,
        demo_write_enabled: ENABLE_GPU_DEMO_WRITE,
    }
}
