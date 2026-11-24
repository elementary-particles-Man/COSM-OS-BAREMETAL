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
use alloc::vec::Vec;
use std::cell::RefCell;
use storage::block_device::BlockIoDevice;
use storage::cse_storage_bridge::*;
use storage::physical_rw_queue::{PhysicalIoError, PhysicalRwQueue};
use storage::replica_3n::Replica3nLocation;

struct MockDev {
    data: RefCell<Vec<u8>>,
    mismatch: bool,
}

impl MockDev {
    fn new() -> Self {
        Self {
            data: RefCell::new(vec![0; 8192 * 512]),
            mismatch: false,
        }
    }
}

impl BlockIoDevice for MockDev {
    fn write_blocks(&mut self, lba: u64, buf: &[u8]) -> Result<usize, PhysicalIoError> {
        let start = (lba as usize) * 512;
        let mut d = self.data.borrow_mut();
        if start + buf.len() > d.len() {
            d.resize(start + buf.len(), 0);
        }
        d[start..start + buf.len()].copy_from_slice(buf);
        Ok(buf.len())
    }

    fn flush_device(&mut self) -> Result<(), PhysicalIoError> {
        Ok(())
    }

    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, PhysicalIoError> {
        let start = (lba as usize) * 512;
        let d = self.data.borrow();
        buf.copy_from_slice(&d[start..start + buf.len()]);
        if self.mismatch {
            buf[0] ^= 1;
        }
        Ok(buf.len())
    }
}

struct MockCseProvider {
    encode_calls: usize,
    decode_calls: usize,
    fail_encode: bool,
    fail_decode: bool,
}

impl MockCseProvider {
    fn new() -> Self {
        Self {
            encode_calls: 0,
            decode_calls: 0,
            fail_encode: false,
            fail_decode: false,
        }
    }
}

impl CseStorageProvider for MockCseProvider {
    fn encode_storage4096(
        &mut self,
        plain: Storage4096PlainBlock,
        _binding: StorageEffectiveMkBindingV1,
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
        _binding: StorageEffectiveMkBindingV1,
    ) -> Result<Storage4096PlainBlock, CseStorageError> {
        self.decode_calls += 1;
        if self.fail_decode {
            return Err(CseStorageError::CseDecodeFailed);
        }
        Storage4096PlainBlock::from_bytes(encoded.as_bytes())
    }
}

fn sample_binding() -> StorageEffectiveMkBindingV1 {
    StorageEffectiveMkBindingV1::new(
        1,
        1,
        [0xAA; 32],
        [0xBB; 32],
        4096,
    )
}

#[test]
fn cse_case_01_unavailable_cse_rejects_before_queue() {
    let mut provider = UnavailableCseProvider;
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![7; 4096]).unwrap();

    let res = CseStorageBridge::enqueue_write(&mut provider, &mut queue, 1, 1, sample_binding(), plain);
    assert_eq!(res, Err(CseStorageError::CseUnavailable));
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn cse_case_02_encode_and_enqueue_success() {
    let mut provider = MockCseProvider::new();
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![0x42; 4096]).unwrap();

    let res = CseStorageBridge::enqueue_write(&mut provider, &mut queue, 401, 10, sample_binding(), plain);
    assert_eq!(res, Ok(()));
    assert_eq!(queue.pending_count(), 1);
    assert_eq!(queue.requests()[0].payload.len(), 4096);
    assert!(!queue.requests()[0].completed);
}

#[test]
fn cse_case_03_read_mismatch_skips_decode_and_keeps_output() {
    let mut provider = MockCseProvider::new();
    let mut a = MockDev::new();
    let mut b = MockDev::new();
    let mut c = MockDev::new();
    c.mismatch = true;

    let mut output = vec![0xCC; 4096];
    let result = CseStorageBridge::read_decode(
        &mut provider,
        sample_binding(),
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
fn cse_case_04_binding_encoding_format() {
    let binding = sample_binding();
    let encoded = binding.encode();
    assert_eq!(encoded.len(), 119);
    assert_eq!(&encoded[0..33], StorageEffectiveMkBindingV1::DOMAIN);
    assert_eq!(u16::from_le_bytes(encoded[33..35].try_into().unwrap()), 1); // version 1
    assert_eq!(u16::from_le_bytes(encoded[35..37].try_into().unwrap()), 2); // UnitKind 2 (Storage4096)
    assert_eq!(u64::from_le_bytes(encoded[107..115].try_into().unwrap()), 4096); // LBA
}
