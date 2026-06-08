pub mod boot_info;

use boot_info::BootInfo;

#[derive(Debug, PartialEq, Eq)]
pub enum BootHandoffState {
    MinimalSmokeBoot,
    MemoryMapProvided,
    FramebufferProvided,
    FullEarlyHandoff,
}

/// Validate only the immutable BOOT-TUFF handoff shape.
///
/// Boot does not initialize memory, GPU, storage, or SIMD. Those subsystems
/// consume this typed handoff after the serial panic path is available.
pub fn validate(info: &BootInfo) -> BootHandoffState {
    let has_memory_map = info.memory_map_addr != 0 && info.memory_map_entry_count != 0;
    let has_framebuffer = info.framebuffer_addr != 0 && info.framebuffer_size != 0;

    match (has_memory_map, has_framebuffer) {
        (true, true) => BootHandoffState::FullEarlyHandoff,
        (true, false) => BootHandoffState::MemoryMapProvided,
        (false, true) => BootHandoffState::FramebufferProvided,
        (false, false) => BootHandoffState::MinimalSmokeBoot,
    }
}
