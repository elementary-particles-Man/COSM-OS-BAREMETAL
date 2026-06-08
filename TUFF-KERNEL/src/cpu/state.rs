use core::sync::atomic::{AtomicBool, Ordering};

/// CPU Runtime State
///
/// Tracks whether certain CPU features are fully initialized and safe for
/// use in interrupt contexts.
pub struct CpuState {
    /// True if XSAVE/XRSTOR is safe for the current context.
    pub xsave_enabled: AtomicBool,
}

pub static CPU_STATE: CpuState = CpuState {
    xsave_enabled: AtomicBool::new(false),
};

pub fn is_simd_enabled() -> bool {
    CPU_STATE.xsave_enabled.load(Ordering::SeqCst)
}

pub fn set_simd_enabled(enabled: bool) {
    CPU_STATE.xsave_enabled.store(enabled, Ordering::SeqCst);
}
