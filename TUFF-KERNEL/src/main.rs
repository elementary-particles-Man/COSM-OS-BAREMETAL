#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

#[macro_use]
extern crate tuff_kernel;

use core::arch::asm;
use uefi::prelude::*;

use tuff_kernel::boot;
mod gdt;
mod interrupts;
mod kernel_security;
use tuff_kernel::memory::early_legacy;
mod paging;
mod pci;
mod simd;
mod task;
mod virtio_blk;
mod zram;

use tuff_kernel::{cpu, serial};

use core::sync::atomic::Ordering;
use core::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};
use task::{executor::Executor, Task};

// --- 非同期スリープの実装 ---
struct SleepFuture {
    target_tick: u64,
    registered: bool,
}

impl SleepFuture {
    fn new(ticks: u64) -> Self {
        let current = interrupts::TICKS.load(Ordering::Relaxed);
        SleepFuture {
            target_tick: current + ticks,
            registered: false,
        }
    }
}

impl Future for SleepFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context) -> Poll<()> {
        let this = self.get_mut();
        let current = interrupts::TICKS.load(Ordering::Relaxed);
        if current >= this.target_tick {
            Poll::Ready(())
        } else {
            if !this.registered {
                // Register waker to be woken by timer interrupt
                interrupts::add_sleep_waker(this.target_tick, cx.waker().clone());
                this.registered = true;
            }
            Poll::Pending
        }
    }
}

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

    kernel_security::assert_secret_fd_boundary_sealed();

    // The final UEFI memory map is copied into kernel-owned storage after ExitBootServices.
    static mut BOOT_MEMORY_MAP: [core::mem::MaybeUninit<uefi::table::boot::MemoryDescriptor>; 512] =
        [core::mem::MaybeUninit::uninit(); 512];

    // Query framebuffer before exit using the safe BootServices API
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

    // Query LoadedImage to get the actual kernel image range from the current image_handle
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
        return Status::LOAD_ERROR;
    }

    // Exit boot services first; only this final map is valid for the kernel.
    serial_println!("TUFF-BOOT: Attempting to exit UEFI Boot Services...");
    let (_runtime_system_table, mmap) = system_table.exit_boot_services();
    let count = mmap.entries().count();
    if count > 512 {
        panic!("final UEFI memory map exceeds kernel buffer capacity");
    }
    unsafe {
        for (i, desc) in mmap.entries().enumerate() {
            BOOT_MEMORY_MAP[i].write(*desc);
        }
        _k_boot_info.memory_map_addr = BOOT_MEMORY_MAP.as_ptr() as u64;
    }
    _k_boot_info.memory_map_entry_count = count as u64;
    _k_boot_info.memory_map_captured = true;
    _k_boot_info.boot_services_exited = true;
    serial_println!("TUFF-BOOT: Successfully exited UEFI Boot Services.");
    serial_println!(
        "TUFF-BOOT: Final memory map captured ({} descriptors).",
        count
    );

    // Disable interrupts immediately after exiting UEFI Boot Services to prevent legacy interrupts
    // from triggering page faults after page table swap.
    x86_64::instructions::interrupts::disable();

    // Initialize kernel-owned memory manager and allocator using the captured memory map
    if let Err(reason) = early_legacy::init_memory(&_k_boot_info) {
        panic!("memory initialization failed: {}", reason);
    }

    // Switch to our custom page tables with NX boundaries AFTER exit_boot_services
    unsafe {
        paging::init_paging(&_k_boot_info).expect("Failed to initialize NX paging");
    }
    zram::init();

    // Initialize FrameAllocatorPlan from BootInfo memory map
    let _fa_plan =
        tuff_kernel::memory::frame_allocator::FrameAllocatorPlan::from_boot_info(&_k_boot_info);

    serial_println!("TUFF-KERNEL: Asserting absolute control over CPU (GDT/IDT)...");

    gdt::init();
    interrupts::init_idt();
    unsafe {
        let mut pics = interrupts::PICS.lock();
        pics.initialize();
        pics.write_masks(0xFE, 0xFF);
    }

    let mut executor = Executor::new();
    if executor
        .spawn(Task::new(async_cpu_fallback_task()))
        .is_err()
    {
        panic!("required CPU heartbeat task could not be scheduled");
    }

    serial_println!("TUFF-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    x86_64::instructions::interrupts::enable();
    serial_println!("TUFF-KERNEL: OS Tick Active. Entering Async Executor loop.");

    executor.run();
}

async fn async_cpu_fallback_task() {
    serial_println!("TUFF-ASYNC: CPU-Sovereign mode active.");
    loop {
        SleepFuture::new(50).await;
        let current_tick = interrupts::TICKS.load(Ordering::Relaxed);
        serial_println!(
            "TUFF-ASYNC [CPU-TASK]: Heartbeat. OS Tick: {}",
            current_tick
        );
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    serial_println!("\n[!!!] TUFF-KERNEL SOVEREIGN PANIC [!!!]");
    serial_println!("Nature: {}", info);
    serial_println!("System halted. The core remains pure.");
    loop {
        unsafe {
            asm!("hlt");
        }
    }
}
