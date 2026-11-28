#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GpgpuAbiVersion {
    Unknown = 0,
    V1 = 1,
}

pub const GPGPU_ABI_VERSION: u32 = GpgpuAbiVersion::V1 as u32;
/// Canonical shared implementation for hosted Vulkan and product adapters.
pub const COSM_GPGPU_CANONICAL_REPOSITORY: &str = "https://github.com/elementary-particles-Man/COSM-GPGPU";
pub const COSM_GPGPU_CONTRACT_VERSION: u32 = 1;
pub const GPGPU_FALLBACK_REASON_NONE: u32 = 0;
pub const GPGPU_STATUS_OK: u32 = 0;
pub const GPGPU_STATUS_REJECTED: u32 = 1;
/// Request was accepted for asynchronous execution; no computation is complete yet.
pub const GPGPU_STATUS_PENDING: u32 = 2;

impl GpgpuAbiVersion {
    pub const fn current() -> u32 {
        GPGPU_ABI_VERSION
    }
}

impl GpuFallbackReason {
    pub const fn from_abi(value: u32) -> Option<Self> {
        match value {
            1 => Some(Self::NotInitialized),
            2 => Some(Self::DisabledByPolicy),
            3 => Some(Self::CapabilityUnavailable),
            4 => Some(Self::BelowBatchThreshold),
            5 => Some(Self::Timeout),
            6 => Some(Self::SubmissionRejected),
            7 => Some(Self::DriverUnavailable),
            8 => Some(Self::NotVerified),
            9 => Some(Self::PolicyDisabled),
            10 => Some(Self::QueueFull),
            11 => Some(Self::DmaRejected),
            12 => Some(Self::RuntimeUnavailable),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u32)]
pub enum GpuWorkloadClass {
    MaintenanceHashing = 1,
    AuditScan = 2,
    PacketPreclassification = 3,
    BulkPrefilter = 4,
    UserAuthScan = 5,
    StorageAuditN = 6,
    Graphics = 7,
    SceneHashing = 8,
    SurfaceRegistryScan = 9,
    SelectionAudit = 10,
    FramePreflight = 11,
    BulkMemoryScan = 12,
    BulkHashing = 13,
    StorageAudit = 14,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GpuExecutionPath {
    Gpu = 1,
    CpuFallback = 2,
    GpuBoundary = 3,
    Rejected = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum GpuFallbackReason {
    NotInitialized = 1,
    DisabledByPolicy = 2,
    CapabilityUnavailable = 3,
    BelowBatchThreshold = 4,
    Timeout = 5,
    SubmissionRejected = 6,
    DriverUnavailable = 7,
    NotVerified = 8,
    PolicyDisabled = 9,
    QueueFull = 10,
    DmaRejected = 11,
    RuntimeUnavailable = 12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct GpgpuRequestDescriptor {
    pub request_id: u64,
    pub workload: GpuWorkloadClass,
    pub payload_addr: u64,
    pub payload_len: u64,
    pub flags: u32,
    pub policy_epoch: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct GpgpuCompletionDescriptor {
    pub request_id: u64,
    pub path: GpuExecutionPath,
    pub processed_bytes: u64,
    pub processed_items: u64,
    pub status: u32,
    pub fallback_reason: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct GpgpuBufferDescriptor {
    pub phys_addr: u64,
    pub len: u64,
    pub flags: u32,
}
