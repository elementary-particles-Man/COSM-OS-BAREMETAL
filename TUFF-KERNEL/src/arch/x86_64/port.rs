/// Write one byte to an x86 I/O port.
///
/// Unsafe boundary: raw port I/O is constrained to this file. Higher layers
/// must expose typed devices instead of letting arbitrary modules emit `out`.
#[inline(always)]
pub fn outb(port: u16, value: u8) {
    unsafe {
        core::arch::asm!(
            "out dx, al",
            in("dx") port,
            in("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }
}
