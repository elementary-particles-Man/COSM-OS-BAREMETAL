pub mod task;

pub fn halt_forever() -> ! {
    crate::arch::current::halt::halt_loop()
}
