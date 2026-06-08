#![no_std]

extern crate alloc;

#[macro_use]
pub mod serial;

pub mod arch;
pub mod boot;
pub mod bus;
pub mod cpu;
pub mod gpu;
pub mod log;
pub mod memory;
pub mod scheduler;
pub mod security;
pub mod simd;
pub mod storage;

/// グローバルな println! マクロの提供 (シリアルポート経由)
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => ($crate::log::_print(format_args!($($arg)*)));
}

#[macro_export]
macro_rules! println {
    () => ($crate::print!("\n"));
    ($($arg:tt)*) => ($crate::print!("{}\n", format_args!($($arg)*)));
}
