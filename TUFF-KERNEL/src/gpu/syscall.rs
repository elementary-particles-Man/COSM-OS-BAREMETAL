use crate::gpu::contract::{
    GpgpuCompletionDescriptor, GpgpuRequestDescriptor, GpuExecutionPath, GpuFallbackReason,
    GPGPU_FALLBACK_REASON_NONE, GPGPU_STATUS_OK, GPGPU_STATUS_REJECTED,
};
use crate::gpu::policy::GpgpuKernelPolicy;
use crate::gpu::ring::GpgpuRequestRing;

pub fn gpgpu_submit_boundary(
    policy: &GpgpuKernelPolicy,
    ring: &mut GpgpuRequestRing,
    request: GpgpuRequestDescriptor,
) -> GpgpuCompletionDescriptor {
    if !policy.allows(request.workload) {
        return GpgpuCompletionDescriptor {
            request_id: request.request_id,
            path: GpuExecutionPath::Rejected,
            processed_bytes: 0,
            processed_items: 0,
            status: GPGPU_STATUS_REJECTED,
            fallback_reason: GpuFallbackReason::PolicyDisabled as u32,
        };
    }

    if ring.is_full() {
        return GpgpuCompletionDescriptor {
            request_id: request.request_id,
            path: GpuExecutionPath::Rejected,
            processed_bytes: 0,
            processed_items: 0,
            status: GPGPU_STATUS_REJECTED,
            fallback_reason: GpuFallbackReason::QueueFull as u32,
        };
    }

    // Submit to ring for userspace tuff-gpgpu runtime to pick up
    let _ = ring.push(request);

    GpgpuCompletionDescriptor {
        request_id: request.request_id,
        path: GpuExecutionPath::GpuBoundary,
        processed_bytes: 0,
        processed_items: 0,
        status: GPGPU_STATUS_OK,
        fallback_reason: GPGPU_FALLBACK_REASON_NONE,
    }
}
