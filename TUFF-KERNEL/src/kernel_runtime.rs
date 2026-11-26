use crate::gdt;
use crate::interrupts;
use crate::task::{
    executor::Executor,
    timer::{sleep_ticks, sleep_until},
    timer_policy::deadline_from,
    Task,
};
use alloc::sync::Arc;
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::task::{Context, Poll};
use core::{future::Future, pin::Pin};
use cosm_kernel::boot::boot_info::{
    BootInfo, BootMemoryDescriptorV1, BOOT_HANDOFF_REQUIRED_FLAGS, BOOT_MEMORY_DESCRIPTOR_V1_SIZE,
    MAX_BOOT_MEMORY_DESCRIPTORS,
};
use cosm_kernel::cpu;
use cosm_kernel::memory::{frame_allocator::FRAME_ALLOCATOR, heap, paging};

extern "C" {
    static __runtime_stack_bottom: u8;
    static __runtime_stack_top: u8;
}

#[inline(never)]
unsafe fn linker_symbol_address(symbol: *const u8) -> u64 {
    let mut address = symbol as u64;
    asm!("/* {0} */", inout(reg) address, options(nomem, nostack));
    address
}

fn current_rsp() -> u64 {
    let rsp: u64;
    unsafe {
        asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack));
    }
    rsp
}

fn fatal_halt(reason: &str) -> ! {
    serial_println!("COSM-KERNEL: FATAL: {}", reason);
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

async fn timer_sleep_probe() {
    let start_tick = interrupts::timer_ticks();
    let sleep = match sleep_ticks(5) {
        Ok(sleep) => sleep,
        Err(e) => fatal_halt(e),
    };
    let deadline_tick = sleep.deadline_tick();
    serial_println!(
        "COSM-KERNEL: TIMER_SLEEP_ARMED start_tick={} deadline_tick={} delta_ticks=5",
        start_tick,
        deadline_tick
    );
    sleep.await;
    let observed_tick = interrupts::timer_ticks();
    if observed_tick < deadline_tick {
        fatal_halt("timer sleep resumed before its deadline");
    }
    serial_println!(
        "COSM-KERNEL: TIMER_SLEEP_WOKE observed_tick={} deadline_tick={} delta_ticks=5",
        observed_tick,
        deadline_tick
    );
}

static MULTISLEEP_WAKE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

async fn multisleep_probe(
    id: &'static str,
    deadline_tick: u64,
    delta_ticks: u64,
    expected_sequence: u64,
    is_late: bool,
) {
    let sleep = match sleep_until(deadline_tick) {
        Ok(sleep) => sleep,
        Err(e) => fatal_halt(e),
    };
    serial_println!(
        "COSM-KERNEL: MULTISLEEP_ARMED id={} deadline_tick={} delta_ticks={} expected_sequence={}",
        id,
        deadline_tick,
        delta_ticks,
        expected_sequence
    );
    sleep.await;
    let observed_tick = interrupts::timer_ticks();
    if observed_tick < deadline_tick {
        fatal_halt("multi-sleep resumed before its deadline");
    }
    let sequence = MULTISLEEP_WAKE_SEQUENCE.fetch_add(1, Ordering::AcqRel) + 1;
    if sequence != expected_sequence {
        fatal_halt("multi-sleep wake order mismatch");
    }
    if is_late && MULTISLEEP_WAKE_SEQUENCE.load(Ordering::Acquire) != 4 {
        fatal_halt("multi-sleep wake count mismatch");
    }
    serial_println!(
        "COSM-KERNEL: MULTISLEEP_WOKE id={} observed_tick={} deadline_tick={} sequence={}",
        id,
        observed_tick,
        deadline_tick,
        sequence
    );
    if is_late {
        serial_println!(
            "COSM-KERNEL: MULTISLEEP_COMPLETE wake_count=4 order=early,same_a,same_b,late"
        );
    }
}

static EXECUTOR_FAIRNESS_TIMER_WOKE: AtomicBool = AtomicBool::new(false);
static EXECUTOR_FAIRNESS_SPINNER_POLLS: AtomicU64 = AtomicU64::new(0);

struct ExecutorFairnessSpinner;

impl Future for ExecutorFairnessSpinner {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        let polls = EXECUTOR_FAIRNESS_SPINNER_POLLS.fetch_add(1, Ordering::AcqRel) + 1;
        if !EXECUTOR_FAIRNESS_TIMER_WOKE.load(Ordering::Acquire) {
            _cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        let observed_tick = interrupts::timer_ticks();
        if polls <= 1 {
            fatal_halt("executor fairness spinner did not self-wake");
        }
        serial_println!(
            "COSM-KERNEL: EXECUTOR_FAIRNESS_SPINNER_EXIT observed_tick={} polls={}",
            observed_tick,
            polls
        );
        serial_println!("COSM-KERNEL: EXECUTOR_FAIRNESS_COMPLETE timer_woke=1 wake_drops=0");
        Poll::Ready(())
    }
}

async fn executor_fairness_timer_probe(deadline_tick: u64, wake_drops: Arc<AtomicU64>) {
    let sleep = match sleep_until(deadline_tick) {
        Ok(sleep) => sleep,
        Err(e) => fatal_halt(e),
    };
    serial_println!(
        "COSM-KERNEL: EXECUTOR_FAIRNESS_TIMER_ARMED deadline_tick={} delta_ticks=15",
        deadline_tick
    );
    sleep.await;
    let observed_tick = interrupts::timer_ticks();
    if observed_tick < deadline_tick {
        fatal_halt("executor fairness timer woke before its deadline");
    }
    let spinner_polls = EXECUTOR_FAIRNESS_SPINNER_POLLS.load(Ordering::Acquire);
    if spinner_polls == 0 {
        fatal_halt("executor fairness spinner was never polled");
    }
    if wake_drops.load(Ordering::Acquire) != 0 {
        fatal_halt("executor fairness wake queue dropped a wake");
    }
    EXECUTOR_FAIRNESS_TIMER_WOKE.store(true, Ordering::Release);
    serial_println!(
        "COSM-KERNEL: EXECUTOR_FAIRNESS_TIMER_WOKE observed_tick={} deadline_tick={} spinner_polls={}",
        observed_tick,
        deadline_tick,
        spinner_polls
    );
}

pub fn enter(boot_info: &BootInfo) -> ! {
    serial_println!("COSM-KERNEL: Entering canonical kernel runtime...");

    if let Err(e) = boot_info.validate_abi() {
        fatal_halt(e);
    }
    if boot_info.handoff_flags & BOOT_HANDOFF_REQUIRED_FLAGS != BOOT_HANDOFF_REQUIRED_FLAGS {
        fatal_halt("required boot handoff flags are missing.");
    }
    if !boot_info.boot_services_exited() {
        fatal_halt("boot services have not exited.");
    }
    if !boot_info.memory_map_captured() {
        fatal_halt("memory map has not been captured.");
    }
    if boot_info.memory_map_addr == 0 {
        fatal_halt("memory_map_addr is 0.");
    }
    if boot_info.memory_map_entry_count == 0 {
        fatal_halt("memory_map_entry_count is 0.");
    }

    if boot_info.memory_map_entry_count > MAX_BOOT_MEMORY_DESCRIPTORS {
        fatal_halt("memory_map_entry_count exceeds ABI capacity.");
    }
    if boot_info.memory_map_addr % core::mem::align_of::<BootMemoryDescriptorV1>() as u64 != 0 {
        fatal_halt("memory_map_addr is misaligned.");
    }
    let map_byte_size = match boot_info
        .memory_map_entry_count
        .checked_mul(BOOT_MEMORY_DESCRIPTOR_V1_SIZE as u64)
    {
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

    let stats = match FRAME_ALLOCATOR.lock().init(boot_info) {
        Ok(stats) => stats,
        Err(e) => fatal_halt(e),
    };
    serial_println!("COSM-MEM [FRAME-ALLOC]: Initialization successful.");
    serial_println!(
        "=> Bootstrap capacity frames: {}",
        stats.bootstrap_frames_under_4g
    );
    serial_println!(
        "=> Extended capacity frames: {}",
        stats.extended_frames_above_4g
    );
    serial_println!("=> Total active frames: {}", stats.total_active_frames);

    unsafe {
        match paging::init_paging(boot_info) {
            Ok(info) => serial_println!(
                "=> Paging leaves: 2MiB={}, 4KiB={}, page-table frames={}, highest physical end=0x{:x}",
                info.mapped_2mib_leaves,
                info.mapped_4kib_pages,
                info.page_table_frames,
                info.highest_mapped_phys_end
            ),
            Err(e) => fatal_halt(e),
        }
    };

    let stats_after_paging = FRAME_ALLOCATOR.lock().get_stats();
    serial_println!(
        "=> Allocated frames after paging: {}",
        stats_after_paging.allocated_frames
    );
    serial_println!(
        "=> Free active frames after paging: {}",
        stats_after_paging.free_active_frames
    );

    // This is the final use of BootInfo: reclaimed firmware pages may become allocator-owned.
    let reclaim_stats = match FRAME_ALLOCATOR.lock().reclaim_post_exit_memory(boot_info) {
        Ok(stats) => stats,
        Err(e) => fatal_halt(e),
    };
    serial_println!(
        "COSM-MEM [POST-EBS-RECLAIM]: SUCCESS total={} under4g={} above4g={}",
        reclaim_stats.reclaimed_frames,
        reclaim_stats.bootstrap_frames_under_4g,
        reclaim_stats.extended_frames_above_4g
    );
    let stats_after_reclaim = FRAME_ALLOCATOR.lock().get_stats();
    serial_println!(
        "=> Total active frames after reclaim: {}",
        stats_after_reclaim.total_active_frames
    );
    serial_println!(
        "=> Free active frames after reclaim: {}",
        stats_after_reclaim.free_active_frames
    );

    let activated = match FRAME_ALLOCATOR.lock().activate_extended_memory() {
        Ok(frames) => frames,
        Err(e) => fatal_halt(e),
    };
    let stats_after_activation = FRAME_ALLOCATOR.lock().get_stats();
    serial_println!(
        "=> Extended activation successful: {} frames added",
        activated
    );
    serial_println!(
        "=> Total active frames after activation: {}",
        stats_after_activation.total_active_frames
    );
    serial_println!(
        "=> Free active frames after activation: {}",
        stats_after_activation.free_active_frames
    );

    let heap_info = match heap::init() {
        Ok(info) => info,
        Err(e) => fatal_halt(e),
    };
    let stats_after_heap = FRAME_ALLOCATOR.lock().get_stats();
    serial_println!(
        "COSM-MEM [HEAP]: Heap initialized at 0x{:x} (size: {} bytes, {} MiB)",
        heap_info.start_addr,
        heap_info.size,
        heap_info.size / (1024 * 1024)
    );
    serial_println!(
        "=> Allocated frames after heap: {}",
        stats_after_heap.allocated_frames
    );
    serial_println!(
        "=> Free active frames after heap: {}",
        stats_after_heap.free_active_frames
    );

    #[cfg(feature = "storage-qemu-device-probe")]
    unsafe {
        serial_println!("COSM-STORAGE: PROBE_ISOLATED_DEVICE_IO_BEGIN");
        let locations = match cosm_kernel::bus::pcie::find_legacy_virtio_blocks() {
            Ok(locs) => locs,
            Err(e) => fatal_halt(e),
        };
        serial_println!(
            "COSM-STORAGE: DISCOVERED_DEVICES count=3 dev0=({}:{}) dev1=({}:{}) dev2=({}:{})",
            locations[0].0, locations[0].1,
            locations[1].0, locations[1].1,
            locations[2].0, locations[2].1
        );

        let mut dev0 = match cosm_kernel::storage::virtio_blk_pci::VirtioBlkPci::probe_at(locations[0].0, locations[0].1) {
            Ok(d) => d,
            Err(e) => fatal_halt(e),
        };
        let mut dev1 = match cosm_kernel::storage::virtio_blk_pci::VirtioBlkPci::probe_at(locations[1].0, locations[1].1) {
            Ok(d) => d,
            Err(e) => fatal_halt(e),
        };
        let mut dev2 = match cosm_kernel::storage::virtio_blk_pci::VirtioBlkPci::probe_at(locations[2].0, locations[2].1) {
            Ok(d) => d,
            Err(e) => fatal_halt(e),
        };

        let loc0 = cosm_kernel::storage::replica_3n::Replica3nLocation::with_device_id(dev0.bus, dev0.slot, dev0.device_id);
        let loc1 = cosm_kernel::storage::replica_3n::Replica3nLocation::with_device_id(dev1.bus, dev1.slot, dev1.device_id);
        let loc2 = cosm_kernel::storage::replica_3n::Replica3nLocation::with_device_id(dev2.bus, dev2.slot, dev2.device_id);

        if loc0.is_aliased_with(&loc1) || loc0.is_aliased_with(&loc2) || loc1.is_aliased_with(&loc2) {
            fatal_halt("devices are aliased");
        }
        serial_println!("COSM-STORAGE: DEVICE_IDENTITY_DISTINCT_VERIFIED");

        use cosm_kernel::storage::physical_rw_queue::BlockIoDevice;
        let single_buf = [0xC2u8; 4096];
        let write_count = match dev0.write_blocks(2048, &single_buf) {
            Ok(c) => c,
            Err(_) => fatal_halt("single-device write failed"),
        };
        if write_count != 4096 {
            fatal_halt("single-device write count mismatch");
        }
        if let Err(_) = dev0.flush_device() {
            fatal_halt("single-device flush failed");
        }
        let mut readback_buf = [0u8; 4096];
        let read_count = match dev0.read_blocks(2048, &mut readback_buf) {
            Ok(c) => c,
            Err(_) => fatal_halt("single-device read failed"),
        };
        if read_count != 4096 || readback_buf != single_buf {
            fatal_halt("single-device readback compare mismatch");
        }
        serial_println!("COSM-STORAGE: SINGLE_DEVICE_IO_PASS dev=0 sector=2048 bytes=4096 flush=PASS compare=PASS");

        let (phys_sector, sector_count) = match cosm_kernel::storage::block_device::canonical_4096_to_physical_sectors(1000, 512, dev0.sectors) {
            Ok(res) => res,
            Err(_) => fatal_halt("geometry conversion failed"),
        };
        if phys_sector != 8000 || sector_count != 8 {
            fatal_halt("geometry unexpected result");
        }
        serial_println!("COSM-STORAGE: GEOMETRY_CONVERTED canonical_lba=1000 phys_sector=8000 sectors=8");

        let rep_payload = [0x5Au8; 4096];
        let mut rep_req = cosm_kernel::storage::replica_3n::Replica3nRequest::new();
        match rep_req.verify(
            &rep_payload,
            (loc0, &mut dev0, phys_sector),
            (loc1, &mut dev1, phys_sector),
            (loc2, &mut dev2, phys_sector),
        ) {
            Ok(()) => serial_println!("COSM-STORAGE: QEMU_3N_DEVICE_IO_PASS replicas=3/3 write=PASS flush=PASS readback=PASS compare=PASS"),
            Err(e) => {
                serial_println!("COSM-STORAGE: 3N verify failed: {:?}", e);
                fatal_halt("3N verify failed");
            }
        }

        let mut consistent_buf = [0u8; 4096];
        match cosm_kernel::storage::replica_3n::Replica3nRequest::read_consistent(
            &mut consistent_buf,
            (loc0, &mut dev0, phys_sector),
            (loc1, &mut dev1, phys_sector),
            (loc2, &mut dev2, phys_sector),
        ) {
            Ok(()) => {
                if consistent_buf == rep_payload {
                    serial_println!("COSM-STORAGE: READ_CONSISTENT_PASS verified_3_of_3=true");
                } else {
                    fatal_halt("consistent read buffer byte mismatch");
                }
            }
            Err(e) => {
                serial_println!("COSM-STORAGE: read_consistent failed: {:?}", e);
                fatal_halt("read_consistent failed");
            }
        }

        // Sustained I/O verification spanning across ring wraparound (> 256 requests)
        serial_println!("COSM-STORAGE: SUSTAINED_IO_BEGIN count=300");
        let mut sustained_buf = [0xA5u8; 4096];
        for seq in 0..300u64 {
            let target_lba = 10000 + (seq * 8);
            sustained_buf[0..8].copy_from_slice(&seq.to_le_bytes());
            if let Err(_) = dev0.write_blocks(target_lba, &sustained_buf) {
                fatal_halt("sustained write failed");
            }
            if seq % 50 == 49 {
                if let Err(_) = dev0.flush_device() {
                    fatal_halt("sustained flush failed");
                }
            }
        }
        if let Err(_) = dev0.flush_device() {
            fatal_halt("final sustained flush failed");
        }
        let mut verify_sustained = [0u8; 4096];
        for seq in (0..300u64).step_by(30) {
            let target_lba = 10000 + (seq * 8);
            if let Err(_) = dev0.read_blocks(target_lba, &mut verify_sustained) {
                fatal_halt("sustained readback failed");
            }
            let read_seq = u64::from_le_bytes(verify_sustained[0..8].try_into().unwrap());
            if read_seq != seq || verify_sustained[8..4096] != [0xA5u8; 4088] {
                fatal_halt("sustained readback byte mismatch");
            }
        }
        serial_println!("COSM-STORAGE: SUSTAINED_IO_PASS count=300 ring_wraparound_verified=true");

        serial_println!("COSM-STORAGE: PROBE_ISOLATED_DEVICE_IO_SUCCESS");
    }

    let features = cpu::detect();
    cpu::log_features(&features);

    let runtime_stack_bottom =
        unsafe { linker_symbol_address(&__runtime_stack_bottom as *const u8) };
    let runtime_stack_top = unsafe { linker_symbol_address(&__runtime_stack_top as *const u8) };
    let runtime_rsp = current_rsp();
    if runtime_rsp < runtime_stack_bottom || runtime_rsp >= runtime_stack_top {
        fatal_halt("kernel runtime RSP is outside the runtime stack");
    }

    serial_println!("COSM-KERNEL: Asserting absolute control over CPU (GDT/IDT)...");
    let double_fault_ist = match gdt::init() {
        Ok(info) => info,
        Err(e) => fatal_halt(e),
    };
    if double_fault_ist.ist_top != double_fault_ist.stack_top {
        fatal_halt("double-fault IST top does not match stack top");
    }
    serial_println!(
        "COSM-KERNEL: DOUBLE_FAULT_IST_OWNED guard=0x{:x}-0x{:x} stack=0x{:x}-0x{:x} ist_top=0x{:x}",
        double_fault_ist.guard_start,
        double_fault_ist.guard_end,
        double_fault_ist.stack_bottom,
        double_fault_ist.stack_top,
        double_fault_ist.ist_top
    );
    interrupts::init_idt();
    unsafe {
        let mut pics = interrupts::PICS.lock();
        pics.initialize();
        pics.write_masks(0xFE, 0xFF);
    }

    let pit_config = match interrupts::init_canonical_timer() {
        Ok(config) => config,
        Err(e) => fatal_halt(e),
    };
    if pit_config.command != 0x34
        || pit_config.divisor != 11_932
        || pit_config.channel_port != 0x40
        || pit_config.command_port != 0x43
        || pit_config.target_hz != 100
    {
        fatal_halt("canonical PIT configuration does not match the fixed kernel policy");
    }
    serial_println!(
        "COSM-KERNEL: PIT_TIMER_CANONICALIZED source=8254 channel=0 mode=2 target_hz=100 divisor=11932 irq=0 vector=32"
    );

    let mut executor = Executor::new();
    if let Err(e) = executor.spawn(Task::new(timer_sleep_probe())) {
        fatal_halt(e);
    }

    serial_println!("COSM-KERNEL: Sovereign Executive Stable. Releasing Interrupt Seals...");
    let runtime_rsp = current_rsp();
    if runtime_rsp < runtime_stack_bottom || runtime_rsp >= runtime_stack_top {
        fatal_halt("kernel runtime RSP left the runtime stack");
    }
    serial_println!(
        "COSM-KERNEL: RUNTIME_STACK_PERSISTENT rsp=0x{:x} bottom=0x{:x} top=0x{:x}",
        runtime_rsp,
        runtime_stack_bottom,
        runtime_stack_top
    );
    x86_64::instructions::interrupts::enable();
    let confirmed_ticks = match interrupts::wait_for_canonical_ticks(3) {
        Ok(ticks) => ticks,
        Err(e) => fatal_halt(e),
    };
    if confirmed_ticks < 3 {
        fatal_halt("canonical PIT did not reach the required tick count");
    }
    serial_println!(
        "COSM-KERNEL: PIT_TICKS_CONFIRMED ticks={} minimum=3",
        confirmed_ticks
    );
    let base_tick = interrupts::timer_ticks();
    MULTISLEEP_WAKE_SEQUENCE.store(0, Ordering::Release);
    serial_println!("COSM-KERNEL: MULTISLEEP_BASE base_tick={}", base_tick);
    let early = match deadline_from(base_tick, 10) {
        Ok(deadline) => deadline,
        Err(e) => fatal_halt(e),
    };
    let same_a = match deadline_from(base_tick, 20) {
        Ok(deadline) => deadline,
        Err(e) => fatal_halt(e),
    };
    let same_b = match deadline_from(base_tick, 20) {
        Ok(deadline) => deadline,
        Err(e) => fatal_halt(e),
    };
    let late = match deadline_from(base_tick, 30) {
        Ok(deadline) => deadline,
        Err(e) => fatal_halt(e),
    };
    for (id, deadline, delta, sequence, is_late) in [
        ("early", early, 10, 1, false),
        ("same_a", same_a, 20, 2, false),
        ("same_b", same_b, 20, 3, false),
        ("late", late, 30, 4, true),
    ] {
        if let Err(e) = executor.spawn(Task::new(multisleep_probe(
            id, deadline, delta, sequence, is_late,
        ))) {
            fatal_halt(e);
        }
    }
    let fairness_base_tick = interrupts::timer_ticks();
    let fairness_deadline = match deadline_from(fairness_base_tick, 15) {
        Ok(deadline) => deadline,
        Err(e) => fatal_halt(e),
    };
    EXECUTOR_FAIRNESS_TIMER_WOKE.store(false, Ordering::Release);
    EXECUTOR_FAIRNESS_SPINNER_POLLS.store(0, Ordering::Release);
    serial_println!(
        "COSM-KERNEL: EXECUTOR_FAIRNESS_BASE base_tick={} deadline_tick={} delta_ticks=15",
        fairness_base_tick,
        fairness_deadline
    );
    if let Err(e) = executor.spawn(Task::new(ExecutorFairnessSpinner)) {
        fatal_halt(e);
    }
    if let Err(e) = executor.spawn(Task::new(executor_fairness_timer_probe(
        fairness_deadline,
        executor.wake_drops.clone(),
    ))) {
        fatal_halt(e);
    }
    serial_println!(
        "COSM-KERNEL: EXECUTOR_ENTERED; interrupts enabled; timer source=PIT-CH0-100HZ."
    );

    executor.run();
}
