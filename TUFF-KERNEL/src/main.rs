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

use task::{Task, executor::Executor};
use crate::gpu::GpuCommandRing;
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
            // Waker をキャッシュして、タイマー割り込み時に本来は叩くべき。
            // ここではポーリングベースの簡易実装とするため自分自身を即座に再Wakeする
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

#[entry]
fn main(_image_handle: Handle, system_table: SystemTable<Boot>) -> Status {
    unsafe { serial::COM1.lock().init(); }
    serial_println!("--- TUFF-KERNEL SOVEREIGN REBIRTH (FINAL TUNE) ---");

    // 1. セキュリティ重視のメモリマッピング
    memory::init_memory(&system_table);
    unsafe { paging::init_paging(); }

    // 1.5 ZRAM 圧縮プールの初期化 (Sovereign Heap 稼働後)
    zram::init();

    // 2. 現代的機能の検知
    let features = cpu::detect_features();
    cpu::log_features(&features);

    // 3. PCIe GPU の捕捉
    let mut gpu_mmio_base: Option<u64> = None;
    for bus in 0..=255 {
        for slot in 0..=31 {
            let vendor_id = unsafe { read_pci_config(bus, slot, 0, 0) & 0xFFFF };
            if vendor_id == 0xFFFF { continue; }
            for func in 0..=7 {
                let id_reg = unsafe { read_pci_config(bus, slot, func, 0) };
                if (id_reg & 0xFFFF) == 0xFFFF { continue; }
                let class_reg = unsafe { read_pci_config(bus, slot, func, 0x08) };
                let class = (class_reg >> 24) & 0xFF;
                if class == 0x03 {
                    let base = (id_reg as u64) & !0xF; // 簡易。本来はBAR0読み取り
                    let bar0 = unsafe { read_pci_config(bus, slot, func, 0x10) };
                    let base = (bar0 as u64) & !0xF;
                    gpu_mmio_base = Some(base);
                    unsafe { gpu::test_draw(base); }
                }
            }
        }
    }

    serial_println!("TUFF-KERNEL: Asserting absolute control over CPU (GDT/IDT)...");
    
    // !!! これが欠落していた「絶対防壁」です !!!
    x86_64::instructions::interrupts::disable();

    // 4. コンテキスト主権の確立 (GDT/IDT)
    gdt::init();
    interrupts::init_idt();
    unsafe { 
        let mut pics = interrupts::PICS.lock();
        pics.initialize(); 
        pics.write_masks(0xFE, 0xFF);
    }

    // 5. 非同期実行基盤の起動
    let mut executor = Executor::new();
    
    // 常にCPU監視タスクを起動 (Tickの観測用)
    executor.spawn(Task::new(async_cpu_fallback_task()));

    if let Some(base) = gpu_mmio_base {
        serial_println!("TUFF-KERNEL: GPU Active at 0x{:x}. Submitting non-blocking compute.", base);
        let ring = GpuCommandRing::new(base);
        executor.spawn(Task::new(async_gpu_compute_task(ring)));
    }

    serial_println!("TUFF-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    x86_64::instructions::interrupts::enable(); // タイマー割り込みの受領開始
    serial_println!("TUFF-KERNEL: OS Tick Active. Entering Async Executor loop.");

    executor.run();
}

async fn async_gpu_compute_task(mut ring: GpuCommandRing) {
    serial_println!("TUFF-ASYNC: Initializing Vulkan-compatible Command Submission...");
    
    // 擬似的な初期化待ち (10 Ticks)
    SleepFuture::new(10).await;
    
    serial_println!("TUFF-ASYNC: 10 Ticks passed. Submitting compute shader to GPU.");
    ring.submit_compute_command(0x70FF, 0x3000000);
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

unsafe fn read_pci_config(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    let address = 0x80000000 | ((bus as u32) << 16) | ((slot as u32) << 11) | ((func as u32) << 8) | (offset as u32 & 0xFC);
    asm!("out dx, eax", in("dx") 0xCF8_u16, in("eax") address);
    let mut data: u32;
    asm!("in eax, dx", out("eax") data, in("dx") 0xCFC_u16);
    data
}
