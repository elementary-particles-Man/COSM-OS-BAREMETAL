#[derive(Debug, PartialEq, Eq)]
pub enum FrameAllocatorState {
    RequiresBootMemoryMap,
    Ready,
}

pub struct FrameAllocatorPlan {
    pub state: FrameAllocatorState,
}

impl FrameAllocatorPlan {
    pub const fn pending() -> Self {
        Self {
            state: FrameAllocatorState::RequiresBootMemoryMap,
        }
    }
}
