pub struct GpgpuTelemetry {
    pub total_requests: u64,
    pub accepted_boundary_requests: u64,
    pub rejected_requests: u64,
    pub cpu_fallback_requests: u64,
    pub queue_full_count: u64,
    pub policy_reject_count: u64,
    pub dma_reject_count: u64,
}

impl GpgpuTelemetry {
    pub const fn new() -> Self {
        Self {
            total_requests: 0,
            accepted_boundary_requests: 0,
            rejected_requests: 0,
            cpu_fallback_requests: 0,
            queue_full_count: 0,
            policy_reject_count: 0,
            dma_reject_count: 0,
        }
    }
}

pub static mut GPGPU_TELEMETRY: GpgpuTelemetry = GpgpuTelemetry::new();
