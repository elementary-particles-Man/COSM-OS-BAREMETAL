#![no_std]
#![no_main]
extern crate alloc;
use uefi::prelude::*;
#[entry]
fn main(image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
    let (_rt, mut mmap) = system_table.exit_boot_services();
    for desc in mmap.entries() {
        // desc is &MemoryDescriptor
        let _ = desc.phys_start;
    }
    Status::SUCCESS
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! { loop {} }
