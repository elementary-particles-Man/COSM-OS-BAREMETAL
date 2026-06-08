pub mod panic;
pub mod serial;

use core::fmt;

pub fn init() {
    serial::init();
}

pub fn _print(args: fmt::Arguments) {
    use core::fmt::Write;
    // We ignore errors during printing because we cannot panic while logging.
    let _ = serial::SERIAL1.lock().write_fmt(args);
}

/// 単純なスピンロック (Phase 1 用)
pub struct SpinLock<T> {
    data: core::cell::UnsafeCell<T>,
}

impl<T> SpinLock<T> {
    pub const fn new(data: T) -> Self {
        Self {
            data: core::cell::UnsafeCell::new(data),
        }
    }

    pub fn lock(&self) -> &mut T {
        // Phase 1 では割り込みを考慮しない単純な実装
        unsafe { &mut *self.data.get() }
    }
}

unsafe impl<T> Sync for SpinLock<T> {}
