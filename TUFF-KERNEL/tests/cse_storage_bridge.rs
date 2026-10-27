#![cfg(not(target_os = "uefi"))]
extern crate alloc;
#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}
pub mod storage {
    pub mod block_device {
        include!("../src/storage/block_device.rs");
    }
    pub mod replica_3n {
        include!("../src/storage/replica_3n.rs");
    }
    pub mod physical_rw_queue {
        include!("../src/storage/physical_rw_queue.rs");
    }
    pub mod cse_storage_bridge {
        include!("../src/storage/cse_storage_bridge.rs");
    }
}
use alloc::vec;
use storage::block_device::BlockDevice;
use storage::cse_storage_bridge::*;
use storage::physical_rw_queue::PhysicalRwQueue;
use storage::replica_3n::Replica3nLocation;

struct Dev {
    data: Vec<u8>,
    mismatch: bool,
}
impl Dev {
    fn new() -> Self {
        Self {
            data: vec![0; 8192 * 512],
            mismatch: false,
        }
    }
}
impl BlockDevice for Dev {
    fn block_size(&self) -> u64 {
        512
    }
    fn block_count(&self) -> u64 {
        8192
    }
    fn read_blocks(&mut self, lba: u64, out: &mut [u8]) -> Result<(), &'static str> {
        let start = lba as usize * 512;
        out.copy_from_slice(&self.data[start..start + out.len()]);
        if self.mismatch {
            out[0] ^= 1;
        }
        Ok(())
    }
    fn write_blocks(&mut self, lba: u64, input: &[u8]) -> Result<(), &'static str> {
        let start = lba as usize * 512;
        self.data[start..start + input.len()].copy_from_slice(input);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), &'static str> {
        Ok(())
    }
}

struct Provider {
    encode_calls: usize,
    decode_calls: usize,
    fail_encode: bool,
    fail_decode: bool,
}
impl Provider {
    fn new() -> Self {
        Self {
            encode_calls: 0,
            decode_calls: 0,
            fail_encode: false,
            fail_decode: false,
        }
    }
}
impl CseStorageProvider for Provider {
    fn encode_storage4096(
        &mut self,
        plain: Storage4096PlainBlock,
        _: StorageEffectiveMkBindingV1,
    ) -> Result<Storage4096EncodedBlock, CseStorageError> {
        self.encode_calls += 1;
        if self.fail_encode {
            return Err(CseStorageError::CseEncodeFailed);
        }
        Storage4096EncodedBlock::from_cse_bytes(plain.as_bytes())
    }
    fn decode_storage4096(
        &mut self,
        encoded: Storage4096EncodedBlock,
        _: StorageEffectiveMkBindingV1,
    ) -> Result<Storage4096PlainBlock, CseStorageError> {
        self.decode_calls += 1;
        if self.fail_decode {
            return Err(CseStorageError::CseDecodeFailed);
        }
        Storage4096PlainBlock::from_bytes(encoded.as_bytes())
    }
}
fn binding() -> StorageEffectiveMkBindingV1 {
    StorageEffectiveMkBindingV1 {
        data_id: 1,
        generation: 2,
        lba: 4096,
    }
}

#[test]
fn unavailable_cse_rejects_before_physical_queue() {
    let mut provider = UnavailableCseProvider;
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![7; 4096]).unwrap();
    assert_eq!(
        CseStorageBridge::enqueue_write(&mut provider, &mut queue, 1, 1, binding(), plain),
        Err(CseStorageError::CseUnavailable)
    );
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn read_mismatch_skips_decode_and_keeps_output() {
    let mut provider = Provider::new();
    let mut a = Dev::new();
    let mut b = Dev::new();
    let mut c = Dev::new();
    c.mismatch = true;
    let mut output = vec![0xCC; 4096];
    let result = CseStorageBridge::read_decode(
        &mut provider,
        binding(),
        &mut output,
        (
            (Replica3nLocation::new(0, 1), &mut a, 4096),
            (Replica3nLocation::new(0, 2), &mut b, 4096),
            (Replica3nLocation::new(0, 3), &mut c, 4096),
        ),
    );
    assert_eq!(result, Err(CseStorageError::PhysicalMismatch));
    assert_eq!(provider.decode_calls, 0);
    assert_eq!(output, vec![0xCC; 4096]);
}

#[test]
fn decode_failure_keeps_output_after_consistent_read() {
    let mut provider = Provider::new();
    provider.fail_decode = true;
    let mut a = Dev::new();
    let mut b = Dev::new();
    let mut c = Dev::new();
    a.data[4096 * 512..4096 * 512 + 4096].fill(4);
    b.data.clone_from(&a.data);
    c.data.clone_from(&a.data);
    let mut output = vec![0xCC; 4096];
    let result = CseStorageBridge::read_decode(
        &mut provider,
        binding(),
        &mut output,
        (
            (Replica3nLocation::new(0, 1), &mut a, 4096),
            (Replica3nLocation::new(0, 2), &mut b, 4096),
            (Replica3nLocation::new(0, 3), &mut c, 4096),
        ),
    );
    assert_eq!(result, Err(CseStorageError::CseDecodeFailed));
    assert_eq!(output, vec![0xCC; 4096]);
}
