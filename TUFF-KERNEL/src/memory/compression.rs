/// メモリ圧縮ポリシーとコーデックの定義

pub trait CompressionCodec {
    fn compress(&self, source: &[u8], destination: &mut [u8]) -> Result<usize, CompressionError>;
    fn decompress(&self, source: &[u8], destination: &mut [u8]) -> Result<usize, CompressionError>;
}

#[derive(Debug)]
pub enum CompressionError {
    BufferTooSmall,
    InvalidData,
    NotImplemented,
}

pub enum CompressionPolicy {
    None,
    Lz4,
    Zstd,
}

/// Phase 1: 圧縮コーデックのスケルトン
/// FPU/SIMD コンテキスト管理が完了するまでは SIMD 加速は行わない
pub struct SoftwareCodec;

impl CompressionCodec for SoftwareCodec {
    fn compress(&self, _source: &[u8], _destination: &mut [u8]) -> Result<usize, CompressionError> {
        Err(CompressionError::NotImplemented)
    }
    fn decompress(
        &self,
        _source: &[u8],
        _destination: &mut [u8],
    ) -> Result<usize, CompressionError> {
        Err(CompressionError::NotImplemented)
    }
}
