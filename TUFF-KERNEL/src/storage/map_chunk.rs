#[repr(C, align(4096))]
#[derive(Debug, Clone)]
pub struct MapChunk {
    pub hw_id: u64,
    pub status: u32,
    pub sequence: u32,
    pub entries: [MapEntry; 254],
    pub _padding: [u8; 16],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MapEntry {
    pub lba: u64,
    pub len: u64,
}

impl MapChunk {
    pub fn new(hw_id: u64, status: u32, sequence: u32) -> Self {
        Self {
            hw_id,
            status,
            sequence,
            entries: [MapEntry::default(); 254],
            _padding: [0; 16],
        }
    }
}
