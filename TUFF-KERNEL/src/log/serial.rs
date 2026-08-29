pub fn init() {
    unsafe {
        crate::serial::COM1.lock().init();
    }
}
