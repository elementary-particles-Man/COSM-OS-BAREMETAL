use crate::gdt;
use crate::task::executor::Executor;
use crate::{interrupts, kernel_security, paging};
use core::arch::asm;
use tuff_kernel::boot::boot_info::BootInfo;
use tuff_kernel::{cpu, memory::early_legacy, simd};

fn fatal_halt(reason: &str) -> ! {
    serial_println!("TUFF-KERNEL: FATAL: {}", reason);
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

pub fn enter(boot_info: &BootInfo) -> ! {
    serial_println!("TUFF-KERNEL: Entering canonical kernel runtime...");

    // 1. Security boundary check
    kernel_security::assert_secret_fd_boundary_sealed();

    // 2. BootInfo invariant validation (fail-closed)
    if !boot_info.boot_services_exited {
        fatal_halt("boot_services_exited is false.");
    }
    if !boot_info.memory_map_captured {
        fatal_halt("memory_map_captured is false.");
    }
    if boot_info.memory_map_addr == 0 {
        fatal_halt("memory_map_addr is 0.");
    }
    if boot_info.memory_map_entry_count == 0 {
        fatal_halt("memory_map_entry_count is 0.");
    }

    let desc_size = core::mem::size_of::<uefi::table::boot::MemoryDescriptor>() as u64;
    let map_byte_size = match boot_info.memory_map_entry_count.checked_mul(desc_size) {
        Some(size) => size,
        None => fatal_halt("memory map size overflow"),
    };
    if boot_info
        .memory_map_addr
        .checked_add(map_byte_size)
        .is_none()
    {
        fatal_halt("memory map address space overflow");
    }

    if boot_info.kernel_image_addr == 0 || boot_info.kernel_image_size == 0 {
        fatal_halt("Invalid kernel image bounds (addr or size is 0).");
    }
    if boot_info
        .kernel_image_addr
        .checked_add(boot_info.kernel_image_size)
        .is_none()
    {
        fatal_halt("kernel image address space overflow");
    }

    // memory ownership / allocator foundation
    if let Err(e) = early_legacy::init_memory(boot_info) {
        fatal_halt(e);
    }

    let _fa_plan =
        tuff_kernel::memory::frame_allocator::FrameAllocatorPlan::from_boot_info(boot_info);

    // paging / NX foundation
    unsafe {
        if let Err(_) = paging::init_paging(boot_info) {
            fatal_halt("Failed to initialize NX paging");
        }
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

    // idle/halt
    serial_println!("TUFF-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    x86_64::instructions::interrupts::enable();
    serial_println!("TUFF-KERNEL: OS Tick Active. Entering Async Executor loop.");

    executor.run();
}
