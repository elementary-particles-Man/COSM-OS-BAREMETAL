use crate::gdt;
use crate::task::executor::Executor;
use crate::{interrupts, kernel_security};
use core::arch::asm;
use tuff_kernel::boot::boot_info::BootInfo;
use tuff_kernel::cpu;
use tuff_kernel::memory::{frame_allocator::FRAME_ALLOCATOR, heap, paging};
use tuff_kernel::simd;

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

    // 3. canonical frame allocator init
    let stats = match FRAME_ALLOCATOR.lock().init(boot_info) {
        Ok(stats) => stats,
        Err(e) => fatal_halt(e),
    };
    serial_println!("TUFF-MEM [FRAME-ALLOC]: Initialization successful.");
    serial_println!(
        "=> CONVENTIONAL total frames: {}",
        stats.conventional_total_frames
    );
    serial_println!("=> Usable frames (<4GiB): {}", stats.usable_frames_under_4g);
    serial_println!(
        "=> Deferred frames (>=4GiB): {}",
        stats.deferred_frames_above_4g
    );

    // 4. canonical paging init
    unsafe {
        if let Err(e) = paging::init_paging(boot_info) {
            fatal_halt(e);
        }
    }
    serial_println!("TUFF-MEM [PAGING]: Page-table allocation and identity map established.");

    // 5. canonical heap init
    let heap_info = match heap::init() {
        Ok(info) => info,
        Err(e) => fatal_halt(e),
    };
    serial_println!(
        "TUFF-MEM [HEAP]: Heap initialized at 0x{:x} (size: {} bytes, {} MiB)",
        heap_info.start_addr,
        heap_info.size,
        heap_info.size / (1024 * 1024)
    );

    // 6. CPU feature detection and permitted SIMD state setup
    let features = cpu::detect();
    cpu::log_features(&features);
    cpu::enable_simd(&features);
    simd::dispatch::SimdDispatch::init(&features);

    // 7. GDT / IDT / interrupt foundation
    serial_println!("TUFF-KERNEL: Asserting absolute control over CPU (GDT/IDT)...");
    gdt::init();
    interrupts::init_idt();
    unsafe {
        let mut pics = interrupts::PICS.lock();
        pics.initialize();
        pics.write_masks(0xFE, 0xFF);
    }

    // 8. scheduler/executor foundation
    let mut executor = Executor::new();

    // 9. idle/halt
    serial_println!("TUFF-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    x86_64::instructions::interrupts::enable();
    serial_println!("TUFF-KERNEL: OS Tick Active. Entering Async Executor loop.");

    executor.run();
}
