use crate::gpu::policy::GpgpuKernelPolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VulkanSupportLevel {
    Absent,
    HandoffPresent,
    PolicyVerified,
    RuntimeEnabled,
}

/// GPU 境界/ケーパビリティ記述子
#[derive(Debug)]
pub struct GpuCapability {
    pub vulkan_level: VulkanSupportLevel,
    pub vendor_id: u16,
    pub device_id: u16,
    pub memory_size_mb: u32,
    pub demo_write_enabled: bool,
}

pub const ENABLE_GPU_DEMO_WRITE: bool = false;

pub fn discover_with_policy(policy: &GpgpuKernelPolicy) -> GpuCapability {
    let vulkan_level = if policy.gpgpu_enabled {
        VulkanSupportLevel::PolicyVerified
    } else {
        VulkanSupportLevel::Absent
    };

    GpuCapability {
        vulkan_level,
        vendor_id: 0,
        device_id: 0,
        memory_size_mb: 0,
        demo_write_enabled: ENABLE_GPU_DEMO_WRITE,
    }
}

pub fn discover_boundary_only() -> GpuCapability {
    GpuCapability {
        vulkan_level: VulkanSupportLevel::Absent,
        vendor_id: 0,
        device_id: 0,
        memory_size_mb: 0,
        demo_write_enabled: ENABLE_GPU_DEMO_WRITE,
    }
}
