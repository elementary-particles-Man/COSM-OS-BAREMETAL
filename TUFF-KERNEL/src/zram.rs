use alloc::vec::Vec;
use lz4_flex::compress_prepend_size;
use lz4_flex::decompress_size_prepended;
use spin::Mutex;

/// ベアメタル環境におけるインメモリ圧縮プール (Sovereign ZRAM)
/// TUFF-OS の Unique Queue (UQ) やページキャッシュを透過的に圧縮・伸張する。
pub struct SovereignZram {
    total_uncompressed_bytes: usize,
    total_compressed_bytes: usize,
    blocks: Vec<Vec<u8>>,
}

lazy_static::lazy_static! {
    pub static ref ZRAM_POOL: Mutex<SovereignZram> = Mutex::new(SovereignZram::new());
}

impl SovereignZram {
    pub fn new() -> Self {
        Self {
            total_uncompressed_bytes: 0,
            total_compressed_bytes: 0,
            blocks: Vec::new(),
        }
    }

    /// データを圧縮してプールに格納し、ブロックID（インデックス）を返す。
    pub fn store(&mut self, data: &[u8]) -> usize {
        let compressed = compress_prepend_size(data);

        self.total_uncompressed_bytes = self.total_uncompressed_bytes.saturating_add(data.len());
        self.total_compressed_bytes = self.total_compressed_bytes.saturating_add(compressed.len());

        let id = self.blocks.len();
        self.blocks.push(compressed);

        id
    }

    /// 指定されたブロックIDのデータを伸張して返す。
    pub fn load(&self, id: usize) -> Option<Vec<u8>> {
        let compressed = self.blocks.get(id)?;
        match decompress_size_prepended(compressed) {
            Ok(decompressed) => Some(decompressed),
            Err(_) => {
                serial_println!(
                    "TUFF-COMMANDER [ZRAM]: Decompression error at block ID {}",
                    id
                );
                None
            }
        }
    }

    pub fn print_stats(&self) {
        if self.total_uncompressed_bytes == 0 || self.total_compressed_bytes == 0 {
            serial_println!("TUFF-ZRAM: Pool is empty.");
            return;
        }

        let ratio_x100 =
            (self.total_uncompressed_bytes.saturating_mul(10_000)) / self.total_compressed_bytes;
        serial_println!(
            "TUFF-ZRAM STATS: {} blocks | Uncompressed: {} B | Compressed: {} B | Ratio: {}.{:02}x",
            self.blocks.len(),
            self.total_uncompressed_bytes,
            self.total_compressed_bytes,
            ratio_x100 / 100,
            ratio_x100 % 100
        );
    }
}

pub fn init() {
    serial_println!(
        "TUFF-COMMANDER [ZRAM-01]: Initializing Bare-metal Sovereign ZRAM Pool (LZ4-Flex)..."
    );

    let mut pool = ZRAM_POOL.lock();
    let dummy_data = [0xAA; 4096];

    let id = pool.store(&dummy_data);
    match pool.load(id) {
        Some(retrieved) if retrieved.as_slice() == dummy_data.as_slice() => {
            serial_println!("=> ZRAM Self-test Passed. 4KB Page Compression Active.");
        }
        Some(_) => {
            serial_println!("=> ZRAM Self-test Failed: data mismatch.");
        }
        None => {
            serial_println!("=> ZRAM Self-test Failed: unable to reload compressed block.");
        }
    }

    pool.print_stats();
}
