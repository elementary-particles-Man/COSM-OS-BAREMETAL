use crate::gdt;
use core::arch::asm;
use lazy_static::lazy_static;
use pic8259::ChainedPics;
use spin::Mutex;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame};

pub const PIC_1_OFFSET: u8 = 32;
pub const PIC_2_OFFSET: u8 = PIC_1_OFFSET + 8;
pub const PIC_VECTOR_START: u8 = PIC_1_OFFSET;
pub const PIC_VECTOR_END: u8 = PIC_2_OFFSET + 7;

pub const fn pic_vector_for_irq(irq: u8) -> Option<u8> {
    if irq < 16 {
        Some(PIC_VECTOR_START + irq)
    } else {
        None
    }
}

pub const fn is_pic_vector(vector: u8) -> bool {
    vector >= PIC_VECTOR_START && vector <= PIC_VECTOR_END
}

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
        idt.invalid_opcode.set_handler_fn(invalid_opcode_handler);

        idt[InterruptIndex::Timer.as_usize()].set_handler_fn(timer_interrupt_handler);
        idt[33].set_handler_fn(irq1_handler);
        idt[34].set_handler_fn(irq2_handler);
        idt[35].set_handler_fn(irq3_handler);
        idt[36].set_handler_fn(irq4_handler);
        idt[37].set_handler_fn(irq5_handler);
        idt[38].set_handler_fn(irq6_handler);
        idt[39].set_handler_fn(irq7_handler);
        idt[40].set_handler_fn(irq8_handler);
        idt[41].set_handler_fn(irq9_handler);
        idt[42].set_handler_fn(irq10_handler);
        idt[43].set_handler_fn(irq11_handler);
        idt[44].set_handler_fn(irq12_handler);
        idt[45].set_handler_fn(irq13_handler);
        idt[46].set_handler_fn(irq14_handler);
        idt[47].set_handler_fn(irq15_handler);

        for i in 0..256 {
            if !is_pic_vector(i as u8) && i >= 48 {
                idt[i].set_handler_fn(unexpected_interrupt_handler);
            }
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

#[cfg(feature = "exception-probe")]
pub fn run_exception_probe() -> ! {
    serial_println!("TUFF-IRQ: BREAKPOINT PROBE");
    unsafe { asm!("int3", options(nomem, nostack)) }
    serial_println!("TUFF-IRQ: INVALID OPCODE PROBE");
    unsafe { asm!("ud2", options(nomem, nostack)) }
    unreachable!("invalid opcode probe returned");
}

extern "x86-interrupt" fn page_fault_handler(
    stack_frame: InterruptStackFrame,
    error_code: x86_64::structures::idt::PageFaultErrorCode,
) {
    use x86_64::registers::control::Cr2;
    serial_println!("EXCEPTION: PAGE FAULT at {:?}", Cr2::read());
    serial_println!("Error Code: {:?}\n{:#?}", error_code, stack_frame);
    fatal_exception_halt("PAGE FAULT");
}

extern "x86-interrupt" fn general_protection_handler(
    stack_frame: InterruptStackFrame,
    error_code: u64,
) {
    serial_println!(
        "EXCEPTION: GENERAL PROTECTION FAULT, Error Code: 0x{:x}",
        error_code
    );
    serial_println!("{:#?}", stack_frame);
    fatal_exception_halt("GENERAL PROTECTION FAULT");
}

extern "x86-interrupt" fn double_fault_handler(
    stack_frame: InterruptStackFrame,
    _error_code: u64,
) -> ! {
    serial_println!("!!!! CRITICAL: DOUBLE FAULT !!!!\n{:#?}", stack_frame);
    fatal_exception_halt("DOUBLE FAULT");
}

extern "x86-interrupt" fn invalid_opcode_handler(_stack_frame: InterruptStackFrame) {
    fatal_exception_halt("INVALID OPCODE");
}

fn fatal_exception_halt(reason: &str) -> ! {
    x86_64::instructions::interrupts::disable();
    serial_println!("EXCEPTION: FATAL {}", reason);
    loop {
        unsafe { asm!("hlt", options(nomem, nostack)) }
    }
}

use alloc::collections::BTreeMap;
use core::sync::atomic::{AtomicU64, Ordering};
use core::task::Waker;

pub static TICKS: AtomicU64 = AtomicU64::new(0);

// Use a Mutex-protected BTreeMap for the sleep queue.
// BTreeMap is used to efficiently find tasks by tick.
// Key: target_tick, Value: List of wakers to wake.
pub static SLEEP_QUEUE: Mutex<BTreeMap<u64, alloc::vec::Vec<Waker>>> = Mutex::new(BTreeMap::new());

pub fn add_sleep_waker(target_tick: u64, waker: Waker) {
    let mut queue = SLEEP_QUEUE.lock();
    queue
        .entry(target_tick)
        .or_insert_with(alloc::vec::Vec::new)
        .push(waker);
}

pub fn wake_due_tasks(current_tick: u64) {
    let mut queue = SLEEP_QUEUE.lock();
    while let Some(&tick) = queue.keys().next() {
        if tick <= current_tick {
            if let Some(wakers) = queue.remove(&tick) {
                for waker in wakers {
                    waker.wake();
                }
            }
        } else {
            break;
        }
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

    let tick = TICKS.fetch_add(1, Ordering::Relaxed) + 1;
    if tick % 100 == 0 {
        serial_println!("TUFF-IRQ: TIMER TICKS={}", tick);
    }

    if ENABLE_TIMER_SIMD_SAVE {
        unsafe {
            let xsave_ptr = SIMD_CONTEXT.0.as_ptr();
            asm!("xrstor [{0}]", in(reg) xsave_ptr, in("eax") 0xFFFFFFFFu32, in("edx") 0xFFFFFFFFu32);
        }
    }

    unsafe {
        PICS.lock()
            .notify_end_of_interrupt(pic_vector_for_irq(0).unwrap());
    }
}

macro_rules! define_pic_irq_handler {
    ($name:ident, $irq:expr) => {
        extern "x86-interrupt" fn $name(_stack_frame: InterruptStackFrame) {
            unsafe {
                PICS.lock()
                    .notify_end_of_interrupt(pic_vector_for_irq($irq).unwrap())
            }
        }
    };
}

define_pic_irq_handler!(irq1_handler, 1);
define_pic_irq_handler!(irq2_handler, 2);
define_pic_irq_handler!(irq3_handler, 3);
define_pic_irq_handler!(irq4_handler, 4);
define_pic_irq_handler!(irq5_handler, 5);
define_pic_irq_handler!(irq6_handler, 6);
define_pic_irq_handler!(irq7_handler, 7);
define_pic_irq_handler!(irq8_handler, 8);
define_pic_irq_handler!(irq9_handler, 9);
define_pic_irq_handler!(irq10_handler, 10);
define_pic_irq_handler!(irq11_handler, 11);
define_pic_irq_handler!(irq12_handler, 12);
define_pic_irq_handler!(irq13_handler, 13);
define_pic_irq_handler!(irq14_handler, 14);
define_pic_irq_handler!(irq15_handler, 15);

extern "x86-interrupt" fn unexpected_interrupt_handler(_stack_frame: InterruptStackFrame) {
    fatal_exception_halt("UNEXPECTED NON-PIC INTERRUPT");
}
