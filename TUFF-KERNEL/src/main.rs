#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

#[macro_use]
extern crate tuff_kernel;

use uefi::prelude::*;

use tuff_kernel::boot;
mod gdt;
mod interrupts;
mod kernel_runtime;
mod kernel_security;
#[cfg(feature = "legacy-poc")]
mod pci;
mod task;
#[cfg(feature = "legacy-poc")]
mod virtio_blk;
#[cfg(feature = "legacy-poc")]
mod zram;

use tuff_kernel::serial;

#[entry]
fn main(image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
    unsafe {
        serial::COM1.lock().init();
    }
    serial_println!("--- TUFF-KERNEL SOVEREIGN REBIRTH (REFINED) ---");

    // Construct kernel-owned BootInfo boundary
    let mut _k_boot_info = boot::boot_info::BootInfo::new();
    serial_println!("TUFF-BOOT: Kernel-owned BootInfo boundary initialized (SKELETON).");

    let bt = system_table.boot_services();
    if let Ok(handle) = bt.get_handle_for_protocol::<uefi::proto::console::gop::GraphicsOutput>() {
        if let Ok(mut gop) =
            bt.open_protocol_exclusive::<uefi::proto::console::gop::GraphicsOutput>(handle)
        {
            let mut fb = gop.frame_buffer();
            _k_boot_info.framebuffer_addr = fb.as_mut_ptr() as u64;
            _k_boot_info.framebuffer_size = fb.size() as u64;
            serial_println!(
                "TUFF-BOOT: Framebuffer captured at 0x{:x} (size {} bytes)",
                _k_boot_info.framebuffer_addr,
                _k_boot_info.framebuffer_size
            );
        }
    } else {
        serial_println!("TUFF-BOOT: GOP not found. Serial-only logging active.");
    }

    if let Ok(loaded_image) =
        bt.open_protocol_exclusive::<uefi::proto::loaded_image::LoadedImage>(image_handle)
    {
        let (base, size) = loaded_image.info();
        _k_boot_info.kernel_image_addr = base as u64;
        _k_boot_info.kernel_image_size = size;
        serial_println!(
            "TUFF-BOOT: Kernel image loaded at 0x{:x} (size {} bytes)",
            _k_boot_info.kernel_image_addr,
            _k_boot_info.kernel_image_size
        );
    } else {
        serial_println!("TUFF-BOOT: FATAL: Failed to open LoadedImage protocol on image handle.");
        loop {
            unsafe {
                core::arch::asm!("cli; hlt");
            }
        }
    }

    use boot::boot_info::{
        BootMemoryDescriptorV1, BOOT_HANDOFF_REQUIRED_FLAGS, MAX_BOOT_MEMORY_DESCRIPTORS,
    };
    static mut BOOT_MEMORY_MAP: [core::mem::MaybeUninit<BootMemoryDescriptorV1>;
        MAX_BOOT_MEMORY_DESCRIPTORS as usize] =
        [core::mem::MaybeUninit::uninit(); MAX_BOOT_MEMORY_DESCRIPTORS as usize];

    serial_println!("TUFF-BOOT: Attempting to exit UEFI Boot Services...");
    let (_runtime_system_table, mmap) = system_table.exit_boot_services();
    serial_println!("TUFF-BOOT: Successfully exited UEFI Boot Services.");

    let mut count = 0;
    for desc in mmap.entries() {
        if count >= MAX_BOOT_MEMORY_DESCRIPTORS as usize {
            serial_println!(
                "TUFF-BOOT: FATAL: Memory map exceeds maximum descriptor capacity of {}.",
                MAX_BOOT_MEMORY_DESCRIPTORS
            );
            loop {
                unsafe {
                    core::arch::asm!("cli; hlt");
                }
            }
        }
        unsafe {
            BOOT_MEMORY_MAP[count].write(BootMemoryDescriptorV1 {
                memory_type: desc.ty.0,
                reserved: 0,
                phys_start: desc.phys_start,
                virt_start: desc.virt_start,
                page_count: desc.page_count,
                attributes: desc.att.bits(),
            });
        }
        count += 1;
    }

    _k_boot_info.memory_map_addr = unsafe { BOOT_MEMORY_MAP.as_ptr() as u64 };
    _k_boot_info.memory_map_entry_count = count as u64;
    _k_boot_info.handoff_flags = BOOT_HANDOFF_REQUIRED_FLAGS;

    serial_println!(
        "TUFF-BOOT: Final memory map captured ({} descriptors copied to static buffer)",
        count
    );

    x86_64::instructions::interrupts::disable();

    crate::kernel_runtime::enter(&_k_boot_info);
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    x86_64::instructions::interrupts::disable();
    serial_println!("\n[!!!] TUFF-KERNEL SOVEREIGN PANIC [!!!]");
    serial_println!("Nature: {}", info);
    serial_println!("System halted. The core remains pure.");
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}
