/// ZRAM: 圧縮メモリブロックデバイスの実装
use super::heap::HeapState;
use super::paging::PagingState;

pub struct ZramDevice {
    size: usize,
    capacity: usize,
    // compressed_pages: BTreeMap<PageId, CompressedPage>, // Heap allocator required
}

#[derive(Debug, PartialEq, Eq)]
pub enum ZramAvailability {
    BlockedUntilPagingAndHeap,
    ReadyForSoftwareCodec,
}

impl ZramDevice {
    pub const fn new(capacity: usize) -> Self {
        Self { size: 0, capacity }
    }

    pub fn init(&mut self) {
        // Phase 1: 初期化スケルトン
    }

    pub fn stats(&self) -> ZramStats {
        ZramStats {
            original_size: self.size,
            compressed_size: 0,
            capacity: self.capacity,
        }
    }
}

pub fn availability(paging: PagingState, heap: HeapState) -> ZramAvailability {
    match (paging, heap) {
        (PagingState::Ready, HeapState::Ready) => ZramAvailability::ReadyForSoftwareCodec,
        _ => ZramAvailability::BlockedUntilPagingAndHeap,
    }
}

#[derive(Debug)]
pub struct ZramStats {
    pub original_size: usize,
    pub compressed_size: usize,
    pub capacity: usize,
}

pub const DEFAULT_ZRAM_CAPACITY: usize = 1024 * 1024 * 512;
