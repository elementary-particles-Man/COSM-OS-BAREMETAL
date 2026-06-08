#[derive(Debug, PartialEq, Eq)]
pub enum HeapState {
    RequiresPaging,
    Ready,
}

pub struct HeapPlan {
    pub state: HeapState,
}

impl HeapPlan {
    pub const fn pending() -> Self {
        Self {
            state: HeapState::RequiresPaging,
        }
    }
}
