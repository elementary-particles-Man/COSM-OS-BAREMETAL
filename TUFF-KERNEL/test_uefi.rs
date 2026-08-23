#![no_std]
#![no_main]
extern crate alloc;
use uefi::prelude::*;
#[entry]
fn main(image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
    let (rt, iter) = system_table.exit_boot_services();
    for desc in iter.entries() {
    }
    Status::SUCCESS
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! { loop {} }
