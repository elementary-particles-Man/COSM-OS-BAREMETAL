pub mod panic;
pub mod serial;

use core::fmt;

pub fn init() {
    serial::init();
}

pub fn _print(args: fmt::Arguments) {
    crate::serial::_print(args);
}
