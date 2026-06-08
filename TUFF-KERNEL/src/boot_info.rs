/// Kernel-owned boot information boundary.
/// This structure is designed to be independent of UEFI-specific types.
#[repr(C)]
#[derive(Debug)]
pub struct BootInfo {
    pub memory_map_addr: u64,
    pub memory_map_size: u64,
    pub framebuffer: Option<FramebufferInfo>,
    pub memory_map_captured: bool,
    pub boot_services_exited: bool,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FramebufferInfo {
    pub phys_addr: u64,
    pub size: u64,
    pub stride: u32,
    pub width: u32,
    pub height: u32,
}

impl BootInfo {
    pub fn new() -> Self {
        Self {
            memory_map_addr: 0,
            memory_map_size: 0,
            framebuffer: None,
            memory_map_captured: false,
            boot_services_exited: false,
        }
    }
}
