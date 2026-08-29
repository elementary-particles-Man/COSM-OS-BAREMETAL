pub mod panic;
pub mod serial;

pub fn init() {
    serial::init();
}

pub fn _print(args: core::fmt::Arguments) {
    crate::serial::_print(args);
}
