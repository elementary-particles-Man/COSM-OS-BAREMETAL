#![no_std]
#![no_main]
#![feature(abi_x86_interrupt)]

extern crate alloc;

use uefi::prelude::*;
use core::arch::asm;

mod memory;
mod paging;
mod gpu;
mod cpu;
#[macro_use]
mod serial;
mod gdt;
mod interrupts;
mod task;
mod zram;
mod virtio_blk;
mod pci;
mod kernel_security;

use task::{Task, executor::Executor};
use crate::gpu::GpuCommandRing;
use crate::virtio_blk::VirtioBlk;
use core::{future::Future, pin::Pin, task::{Context, Poll}};
use core::sync::atomic::Ordering;

// --- 非同期スリープの実装 ---
struct SleepFuture {
    target_tick: u64,
}

impl SleepFuture {
    fn new(ticks: u64) -> Self {
        let current = interrupts::TICKS.load(Ordering::Relaxed);
        SleepFuture { target_tick: current + ticks }
    }
}

impl Future for SleepFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context) -> Poll<()> {
        let current = interrupts::TICKS.load(Ordering::Relaxed);
        if current >= self.target_tick {
            Poll::Ready(())
        } else {
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

#[entry]
fn main(_image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
    unsafe { serial::COM1.lock().init(); }
    serial_println!("--- TUFF-KERNEL SOVEREIGN REBIRTH (REFINED) ---");

    kernel_security::assert_secret_fd_boundary_sealed();

    memory::init_memory(&system_table);
    unsafe { paging::init_paging(); }
    zram::init();

    let features = cpu::detect_features();
    cpu::log_features(&features);
    cpu::enable_simd(&features);

    let (gpu_mmio_base, storage_device) = pci::scan_pci_bus();

    serial_println!("TUFF-KERNEL: Asserting absolute control over CPU (GDT/IDT)...");
    x86_64::instructions::interrupts::disable();

    gdt::init();
    interrupts::init_idt();
    unsafe { 
        let mut pics = interrupts::PICS.lock();
        pics.initialize(); 
        pics.write_masks(0xFE, 0xFF);
    }

    let mut executor = Executor::new();
    executor.spawn(Task::new(async_cpu_fallback_task()));

    if let Some(base) = gpu_mmio_base {
        serial_println!("TUFF-KERNEL: GPU Active at 0x{:x}. Submitting non-blocking compute.", base);
        let ring = GpuCommandRing::new(base);
        executor.spawn(Task::new(async_gpu_compute_task(ring)));
    }

    if let Some(disk) = storage_device {
        executor.spawn(Task::new(async_install_task(disk)));
    }

    serial_println!("TUFF-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    x86_64::instructions::interrupts::enable(); 
    serial_println!("TUFF-KERNEL: OS Tick Active. Entering Async Executor loop.");

    executor.run();
}

async fn async_gpu_compute_task(mut ring: GpuCommandRing) {
    serial_println!("TUFF-ASYNC: Initializing Vulkan-compatible Command Submission...");
    SleepFuture::new(10).await;
    serial_println!("TUFF-ASYNC: 10 Ticks passed. Submitting compute shader to GPU.");
    ring.submit_compute_command(0x70FF, 0x3000000);
}

async fn async_install_task(disk: VirtioBlk) {
    serial_println!("TUFF-ASYNC [INSTALL-TASK]: Beginning automated deployment...");
    SleepFuture::new(30).await; 
    disk.perform_installation();
    serial_println!("TUFF-ASYNC [INSTALL-TASK]: Deployment finalized. System ready.");
}

async fn async_cpu_fallback_task() {
    serial_println!("TUFF-ASYNC: CPU-Sovereign mode active.");
    loop {
        SleepFuture::new(50).await;
        let current_tick = interrupts::TICKS.load(Ordering::Relaxed);
        serial_println!("TUFF-ASYNC [CPU-TASK]: Heartbeat. OS Tick: {}", current_tick);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    serial_println!("\n[!!!] TUFF-KERNEL SOVEREIGN PANIC [!!!]");
    serial_println!("Nature: {}", info);
    serial_println!("System halted. The core remains pure.");
    loop { unsafe { asm!("hlt"); } }
}
