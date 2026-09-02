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

core::arch::global_asm!(
    r#"
.section .text.boot,"ax",@progbits
.global _start
.type _start,@function
_start:
    cli
    leaq __bootstrap_stack_top(%rip), %rsp
    andq $-16, %rsp
    xorq %rbp, %rbp
    call kernel_rust_entry
.Lnative_entry_halt:
    cli
    hlt
    jmp .Lnative_entry_halt
.size _start, .-_start
"#,
    options(att_syntax)
);

extern "C" {
    static __bootstrap_stack_bottom: u8;
    static __bootstrap_stack_top: u8;
}

#[no_mangle]
pub extern "sysv64" fn kernel_rust_entry(boot_info: *const BootInfo) -> ! {
    unsafe {
        serial::COM1.lock().init();
    }

    let bootstrap_stack_bottom = unsafe { &__bootstrap_stack_bottom as *const u8 as u64 };
    let bootstrap_stack_top = unsafe { &__bootstrap_stack_top as *const u8 as u64 };
    let current_rsp: u64;
    unsafe {
        asm!("mov {}, rsp", out(reg) current_rsp, options(nomem, nostack));
    }
    if bootstrap_stack_top <= bootstrap_stack_bottom
        || bootstrap_stack_top - bootstrap_stack_bottom != 65536
        || bootstrap_stack_bottom % 4096 != 0
        || bootstrap_stack_top % 4096 != 0
        || current_rsp < bootstrap_stack_bottom
        || current_rsp >= bootstrap_stack_top
    {
        serial_println!(
            "FATAL: native bootstrap stack ownership invalid bottom=0x{:x} top=0x{:x} rsp=0x{:x}",
            bootstrap_stack_bottom,
            bootstrap_stack_top,
            current_rsp
        );
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack));
            }
        }
    }
    serial_println!(
        "TUFF-KERNEL: NATIVE_BOOTSTRAP_STACK_OWNED bottom=0x{:x} top=0x{:x} rsp=0x{:x} size=65536",
        bootstrap_stack_bottom,
        bootstrap_stack_top,
        current_rsp
    );

    if boot_info.is_null() {
        serial_println!("FATAL: boot_info is null");
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack));
            }
        }
    }

    if (boot_info as usize) % core::mem::align_of::<BootInfo>() != 0 {
        serial_println!("FATAL: boot_info is misaligned");
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack));
            }
        }
    }

    let boot_info_ref = unsafe { &*boot_info };

    if let Err(e) = boot_info_ref.validate_abi() {
        serial_println!("FATAL: BootInfo validation failed: {:?}", e);
        loop {
            unsafe {
                asm!("cli; hlt", options(nomem, nostack));
            }
        }
    }

    serial_println!("TUFF-KERNEL: native ELF _start accepted BootInfo ABI v1.");

    crate::kernel_runtime::enter(boot_info_ref)
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }
    serial_println!("{}", info);
    loop {
        unsafe {
            asm!("cli; hlt", options(nomem, nostack));
        }
    }
}

#[alloc_error_handler]
fn alloc_error(layout: Layout) -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }
    serial_println!("Allocation error: {:?}", layout);
    loop {
        unsafe {
            asm!("cli; hlt", options(nomem, nostack));
        }
    }
}
