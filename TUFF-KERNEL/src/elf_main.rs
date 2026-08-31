#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]
#![feature(alloc_error_handler)]

extern crate alloc;

#[macro_use]
extern crate tuff_kernel;

mod gdt;
mod interrupts;
mod kernel_runtime;
mod task;

use core::alloc::Layout;
use core::arch::asm;
use core::panic::PanicInfo;
use tuff_kernel::boot::boot_info::BootInfo;
use tuff_kernel::serial;

#[no_mangle]
#[link_section = ".text.boot"]
pub extern "sysv64" fn _start(boot_info: *const BootInfo) -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack, preserves_flags));
    }
    unsafe {
        serial::COM1.lock().init();
    }

    if boot_info.is_null() {
        serial_println!("FATAL: boot_info is null");
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack, preserves_flags));
            }
        }
    }

    if (boot_info as usize) % core::mem::align_of::<BootInfo>() != 0 {
        serial_println!("FATAL: boot_info is misaligned");
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack, preserves_flags));
            }
        }
    }

    let boot_info_ref = unsafe { &*boot_info };

    if let Err(e) = boot_info_ref.validate_abi() {
        serial_println!("FATAL: BootInfo validation failed: {:?}", e);
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack, preserves_flags));
            }
        }
    }

    serial_println!("TUFF-KERNEL: native ELF _start accepted BootInfo ABI v1.");

    crate::kernel_runtime::enter(boot_info_ref)
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack, preserves_flags));
    }
    serial_println!("{}", info);
    loop {
        unsafe {
            asm!("cli; hlt", options(nomem, nostack, preserves_flags));
        }
    }
}

#[alloc_error_handler]
fn alloc_error(layout: Layout) -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack, preserves_flags));
    }
    serial_println!("Allocation error: {:?}", layout);
    loop {
        unsafe {
            asm!("cli; hlt", options(nomem, nostack, preserves_flags));
        }
    }
}
