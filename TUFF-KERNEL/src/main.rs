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
mod paging;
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
    _k_boot_info.boot_services_exited = false;
    serial_println!("TUFF-BOOT: Kernel-owned BootInfo boundary initialized (SKELETON).");

    // Copy/capture the UEFI memory map and framebuffer before exiting boot services.
    static mut BOOT_MEMORY_MAP_BUF: [u64; 4096] = [0u64; 4096];
    static mut BOOT_MEMORY_MAP: [core::mem::MaybeUninit<uefi::table::boot::MemoryDescriptor>; 512] =
        [core::mem::MaybeUninit::uninit(); 512];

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
        serial_println!("TUFF-BOOT: WARNING: Strict kernel image NX partitioning is disabled (fallback mode active).");
    }

    serial_println!("TUFF-BOOT: Attempting to exit UEFI Boot Services...");
    let mmap_buf = unsafe {
        core::slice::from_raw_parts_mut(
            BOOT_MEMORY_MAP_BUF.as_mut_ptr() as *mut u8,
            BOOT_MEMORY_MAP_BUF.len() * core::mem::size_of::<u64>(),
        )
    };
    if let Ok(mmap) = bt.memory_map(mmap_buf) {
        let mut count = 0;
        for (i, desc) in mmap.entries().enumerate() {
            if i < 512 {
                unsafe {
                    BOOT_MEMORY_MAP[i].write(*desc);
                }
                count += 1;
            }
        }
        _k_boot_info.memory_map_addr = unsafe { BOOT_MEMORY_MAP.as_ptr() as u64 };
        _k_boot_info.memory_map_entry_count = count as u64;
        _k_boot_info.memory_map_captured = true;
        serial_println!(
            "TUFF-BOOT: Memory map captured ({} descriptors copied to static buffer)",
            count
        );
    } else {
        serial_println!("TUFF-BOOT: ERROR: Failed to capture memory map.");
    }

    let exit_success = true;
    if exit_success {
        let (_runtime_system_table, _mmap) = system_table.exit_boot_services();
        serial_println!("TUFF-BOOT: Successfully exited UEFI Boot Services.");
        _k_boot_info.boot_services_exited = true;
    } else {
        serial_println!("TUFF-BOOT: WARNING: exit_boot_services skipped (SMOKE FALLBACK MODE).");
        _k_boot_info.boot_services_exited = false;
    }

    x86_64::instructions::interrupts::disable();

    crate::kernel_runtime::enter(&_k_boot_info);
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    serial_println!("\n[!!!] TUFF-KERNEL SOVEREIGN PANIC [!!!]");
    serial_println!("Nature: {}", info);
    serial_println!("System halted. The core remains pure.");
    loop {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}
