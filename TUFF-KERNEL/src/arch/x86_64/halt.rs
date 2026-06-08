/// Enter the x86_64 halt state until the next interrupt.
///
/// Unsafe boundary: this module is the only place the boot path may execute
/// the `hlt` instruction. Callers get a safe API because halting is the
/// intended terminal scheduler state for the current single-core skeleton.
#[inline(always)]
pub fn halt_once() {
    unsafe {
        core::arch::asm!("hlt", options(nomem, nostack, preserves_flags));
    }
}

pub fn halt_loop() -> ! {
    loop {
        halt_once();
    }
}
