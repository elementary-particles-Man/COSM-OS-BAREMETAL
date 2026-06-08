use super::SpinLock;
use core::fmt;

pub static SERIAL1: SpinLock<SerialPort> = SpinLock::new(SerialPort::new(0x3F8));

pub struct SerialPort {
    port: u16,
}

impl SerialPort {
    pub const fn new(port: u16) -> Self {
        Self { port }
    }

    pub fn init(&mut self) {
        // COM1 ポートの初期化 (スタブ)
        // 本来はボーレートの設定などを行う
    }

    fn send(&mut self, data: u8) {
        crate::arch::current::port::outb(self.port, data);
    }
}

impl fmt::Write for SerialPort {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            self.send(byte);
        }
        Ok(())
    }
}

pub fn init() {
    SERIAL1.lock().init();
}
