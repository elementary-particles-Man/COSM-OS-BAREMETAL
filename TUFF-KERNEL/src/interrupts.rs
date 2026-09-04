use crate::gdt;
use core::arch::asm;
use lazy_static::lazy_static;
use pic8259::ChainedPics;
use spin::Mutex;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame};

pub const PIC_1_OFFSET: u8 = 32;
pub const PIC_2_OFFSET: u8 = PIC_1_OFFSET + 8;

pub static PICS: Mutex<ChainedPics> =
    Mutex::new(unsafe { ChainedPics::new(PIC_1_OFFSET, PIC_2_OFFSET) });

#[derive(Debug, Clone, Copy)]
#[repr(u8)]
pub enum InterruptIndex {
    Timer = PIC_1_OFFSET,
}

impl InterruptIndex {
    fn as_u8(self) -> u8 {
        self as u8
    }
    fn as_usize(self) -> usize {
        usize::from(self.as_u8())
    }
}

lazy_static! {
    static ref IDT: InterruptDescriptorTable = {
        let mut idt = InterruptDescriptorTable::new();

        idt.breakpoint.set_handler_fn(breakpoint_handler);
        unsafe {
            idt.double_fault
                .set_handler_fn(double_fault_handler)
                .set_stack_index(gdt::DOUBLE_FAULT_IST_INDEX);
        }
        idt.page_fault.set_handler_fn(page_fault_handler);
        idt.general_protection_fault
            .set_handler_fn(general_protection_handler);

        idt[InterruptIndex::Timer.as_usize()].set_handler_fn(timer_interrupt_handler);

        for i in 32..256 {
            if i == InterruptIndex::Timer.as_usize() {
                continue;
            }
            idt[i].set_handler_fn(generic_ignore_handler);
        }

        idt
    };
}

pub fn init_idt() {
    IDT.load();
}

extern "x86-interrupt" fn breakpoint_handler(_stack_frame: InterruptStackFrame) {
    serial_println!("EXCEPTION: BREAKPOINT");
}

extern "x86-interrupt" fn page_fault_handler(
    stack_frame: InterruptStackFrame,
    error_code: x86_64::structures::idt::PageFaultErrorCode,
) {
    x86_64::instructions::interrupts::disable();
    use x86_64::registers::control::Cr2;
    serial_println!("EXCEPTION: PAGE FAULT at {:?}", Cr2::read());
    serial_println!("Error Code: {:?}\n{:#?}", error_code, stack_frame);
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}

extern "x86-interrupt" fn general_protection_handler(
    stack_frame: InterruptStackFrame,
    error_code: u64,
) {
    x86_64::instructions::interrupts::disable();
    serial_println!(
        "EXCEPTION: GENERAL PROTECTION FAULT, Error Code: 0x{:x}",
        error_code
    );
    serial_println!("{:#?}", stack_frame);
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}

extern "x86-interrupt" fn double_fault_handler(
    stack_frame: InterruptStackFrame,
    _error_code: u64,
) -> ! {
    x86_64::instructions::interrupts::disable();
    serial_println!("!!!! CRITICAL: DOUBLE FAULT !!!!\n{:#?}", stack_frame);
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}

use alloc::collections::BTreeMap;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::task::Waker;

static TICKS: AtomicU64 = AtomicU64::new(0);
static TIMER_SOURCE_INITIALIZED: AtomicBool = AtomicBool::new(false);

pub fn init_canonical_timer(
) -> Result<tuff_kernel::arch::x86_64::pit_policy::PitConfig, &'static str> {
    if x86_64::instructions::interrupts::are_enabled() {
        return Err("canonical timer must be initialized with interrupts disabled");
    }
    if TIMER_SOURCE_INITIALIZED.load(Ordering::Acquire) {
        return Err("canonical timer source is already initialized");
    }

    TICKS.store(0, Ordering::SeqCst);
    let config = tuff_kernel::arch::x86_64::pit::program_canonical_100hz();
    TIMER_SOURCE_INITIALIZED.store(true, Ordering::Release);
    Ok(config)
}

pub fn timer_source_initialized() -> bool {
    TIMER_SOURCE_INITIALIZED.load(Ordering::Acquire)
}

pub fn timer_ticks() -> u64 {
    TICKS.load(Ordering::Acquire)
}

pub fn wait_for_canonical_ticks(minimum: u64) -> Result<u64, &'static str> {
    if minimum == 0 {
        return Err("canonical timer wait minimum must be non-zero");
    }
    if !timer_source_initialized() {
        return Err("canonical timer source is not initialized");
    }
    if !x86_64::instructions::interrupts::are_enabled() {
        return Err("canonical timer wait requires interrupts enabled");
    }

    loop {
        let ticks = timer_ticks();
        if ticks >= minimum {
            return Ok(ticks);
        }
        x86_64::instructions::hlt();
    }
}

// Use a Mutex-protected BTreeMap for the sleep queue.
// BTreeMap is used to efficiently find tasks by tick.
// Key: target_tick, Value: List of wakers to wake.
static SLEEP_QUEUE: Mutex<BTreeMap<u64, alloc::vec::Vec<Waker>>> = Mutex::new(BTreeMap::new());

pub(crate) fn add_sleep_waker(target_tick: u64, waker: Waker) {
    let mut queue = SLEEP_QUEUE.lock();
    queue
        .entry(target_tick)
        .or_insert_with(alloc::vec::Vec::new)
        .push(waker);
}

pub(crate) fn wake_due_tasks(current_tick: u64) {
    let due_wakers = {
        let mut queue = SLEEP_QUEUE.lock();
        let mut due_wakers = alloc::vec::Vec::new();
        while let Some(&tick) = queue.keys().next() {
            if tick <= current_tick {
                if let Some(wakers) = queue.remove(&tick) {
                    due_wakers.extend(wakers);
                }
            } else {
                break;
            }
        }
        due_wakers
    };

    for waker in due_wakers {
        waker.wake();
    }
}

#[repr(align(64))]
struct XsaveArea([u8; 4096]);

static mut SIMD_CONTEXT: XsaveArea = XsaveArea([0; 4096]);

// Gate XSAVE/XRSTOR behind a flag for POC. Default disabled to save cycles.
const ENABLE_TIMER_SIMD_SAVE: bool = false;

extern "x86-interrupt" fn timer_interrupt_handler(_stack_frame: InterruptStackFrame) {
    if ENABLE_TIMER_SIMD_SAVE {
        unsafe {
            let xsave_ptr = SIMD_CONTEXT.0.as_mut_ptr();
            asm!("xsave [{0}]", in(reg) xsave_ptr, in("eax") 0xFFFFFFFFu32, in("edx") 0xFFFFFFFFu32);
        }
    }

    TICKS.fetch_add(1, Ordering::AcqRel);

    if ENABLE_TIMER_SIMD_SAVE {
        unsafe {
            let xsave_ptr = SIMD_CONTEXT.0.as_ptr();
            asm!("xrstor [{0}]", in(reg) xsave_ptr, in("eax") 0xFFFFFFFFu32, in("edx") 0xFFFFFFFFu32);
        }
    }

    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(InterruptIndex::Timer.as_u8());
    }
}

extern "x86-interrupt" fn generic_ignore_handler(_stack_frame: InterruptStackFrame) {
    unsafe {
        let mut pics = PICS.lock();
        pics.notify_end_of_interrupt(PIC_2_OFFSET); // Slave
        pics.notify_end_of_interrupt(PIC_1_OFFSET); // Master
    }
}
