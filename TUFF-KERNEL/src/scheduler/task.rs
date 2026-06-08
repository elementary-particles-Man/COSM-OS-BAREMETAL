#[derive(Debug, PartialEq, Eq)]
pub enum SchedulingMode {
    HaltLoopOnly,
    FutureTimerDriven,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SchedulerBoundary {
    pub mode: SchedulingMode,
}

impl SchedulerBoundary {
    pub const fn halt_loop_only() -> Self {
        Self {
            mode: SchedulingMode::HaltLoopOnly,
        }
    }
}
