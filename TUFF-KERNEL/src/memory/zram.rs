pub struct ZramDevice {
    size: usize,
    capacity: usize,
}

impl ZramDevice {
    pub const fn new(capacity: usize) -> Self {
        Self { size: 0, capacity }
    }

    pub fn init(&mut self) {}

    pub fn stats(&self) -> ZramStats {
        ZramStats {
            original_size: self.size,
            compressed_size: 0,
            capacity: self.capacity,
        }
    }
}

#[derive(Debug)]
pub struct ZramStats {
    pub original_size: usize,
    pub compressed_size: usize,
    pub capacity: usize,
}

pub const DEFAULT_ZRAM_CAPACITY: usize = 1024 * 1024 * 512;
