use crate::gdt;
use crate::task::{executor::Executor, Task};
use crate::{interrupts, kernel_security, paging};
use core::arch::asm;
use tuff_kernel::boot::boot_info::BootInfo;
use tuff_kernel::{cpu, memory::early_legacy, serial, simd};

pub fn enter(boot_info: &BootInfo) -> ! {
    serial_println!("TUFF-KERNEL: Entering canonical kernel runtime...");

    // BootInfo invariant validation
    if !boot_info.boot_services_exited {
        serial_println!("TUFF-KERNEL: FATAL: boot_services_exited is false.");
        loop {
            unsafe { asm!("cli; hlt", options(nomem, nostack)) }
        }
    }
    if boot_info.memory_map_captured
        && (boot_info.memory_map_addr == 0 || boot_info.memory_map_entry_count == 0)
    {
        serial_println!("TUFF-KERNEL: FATAL: Invalid memory map.");
        loop {
            unsafe { asm!("cli; hlt", options(nomem, nostack)) }
        }
    }
    if boot_info.kernel_image_addr == 0 || boot_info.kernel_image_size == 0 {
        serial_println!("TUFF-KERNEL: FATAL: Invalid kernel image bounds.");
        loop {
            unsafe { asm!("cli; hlt", options(nomem, nostack)) }
        }
    }

    // memory ownership / allocator foundation
    early_legacy::init_memory(boot_info);
    let _fa_plan =
        tuff_kernel::memory::frame_allocator::FrameAllocatorPlan::from_boot_info(boot_info);

    // paging / NX foundation
    unsafe {
        paging::init_paging(boot_info).expect("Failed to initialize NX paging");
    }

    // CPU feature detection and permitted SIMD state setup
    let features = cpu::detect();
    cpu::log_features(&features);
    cpu::enable_simd(&features);
    simd::dispatch::SimdDispatch::init(&features);

    // GDT / IDT / interrupt foundation
    serial_println!("TUFF-KERNEL: Asserting absolute control over CPU (GDT/IDT)...");
    gdt::init();
    interrupts::init_idt();
    unsafe {
        let mut pics = interrupts::PICS.lock();
        pics.initialize();
        pics.write_masks(0xFE, 0xFF);
    }

    // scheduler/executor foundation
    let mut executor = Executor::new();

    // idle/halt - we just run the executor (without the legacy tasks)
    serial_println!("TUFF-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    x86_64::instructions::interrupts::enable();
    serial_println!("TUFF-KERNEL: OS Tick Active. Entering Async Executor loop.");

    executor.run();

    loop {
        unsafe { asm!("hlt", options(nomem, nostack)) }
    }
}
