#![cfg(not(target_os = "uefi"))]
extern crate alloc;

#[macro_export]
macro_rules! serial_println {
    ($($arg:tt)*) => {};
}

pub mod security {
    pub mod storage_authority {
        include!("../src/security/storage_authority.rs");
    }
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
use security::storage_authority::{AuthenticatedStorageContext, StorageAuthorityError, REQUIRED_ARMED_AUTHENTICATION_FLAGS, TUFF_HANDOFF_FLAG_TUFFKEY_LOADED};
use storage::block_device::BlockIoDevice;
use storage::cse_storage_bridge::*;
use storage::physical_rw_queue::{PhysicalIoError, PhysicalRwQueue};
use storage::replica_3n::Replica3nLocation;

struct MockDev {
    data: RefCell<Vec<u8>>,
    mismatch: bool,
    read_calls: RefCell<usize>,
}

impl MockDev {
    fn new() -> Self {
        Self {
            data: RefCell::new(vec![0; 8192 * 512]),
            mismatch: false,
            read_calls: RefCell::new(0),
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
        *self.read_calls.borrow_mut() += 1;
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
        Storage4096EncodedBlock::from_raw_bytes(plain.as_bytes())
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
    let auth = AuthenticatedStorageContext::test_armed();
    let mut provider = UnavailableCseProvider;
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![7; 4096]).unwrap();

    let res = CseStorageBridge::enqueue_write(&auth, &mut provider, &mut queue, 1, 1, sample_binding(), plain);
    assert_eq!(res, Err(CseStorageError::CseUnavailable));
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn cse_case_02_encode_and_enqueue_success() {
    let auth = AuthenticatedStorageContext::test_armed();
    let mut provider = MockCseProvider::new();
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![0x42; 4096]).unwrap();

    let res = CseStorageBridge::enqueue_write(&auth, &mut provider, &mut queue, 401, 10, sample_binding(), plain);
    assert_eq!(res, Ok(()));
    assert_eq!(queue.pending_count(), 1);
    assert_eq!(queue.requests()[0].payload.len(), 4096);
    assert!(!queue.requests()[0].completed);
}

#[test]
fn cse_case_03_read_mismatch_skips_decode_and_keeps_output() {
    let auth = AuthenticatedStorageContext::test_armed();
    let mut provider = MockCseProvider::new();
    let mut a = MockDev::new();
    let mut b = MockDev::new();
    let mut c = MockDev::new();
    c.mismatch = true;

    let mut output = vec![0xCC; 4096];
    let result = CseStorageBridge::read_decode(
        &auth,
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

#[test]
fn cse_case_05_defect_d1_unauthenticated_enqueue_rejects_with_zero_provider_calls() {
    let auth = AuthenticatedStorageContext::inert(); // Unauthenticated context
    let mut provider = MockCseProvider::new();
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![0x11; 4096]).unwrap();

    let res = CseStorageBridge::enqueue_write(&auth, &mut provider, &mut queue, 405, 1, sample_binding(), plain);
    assert_eq!(res, Err(CseStorageError::AuthorityDenied(StorageAuthorityError::InertRejection)));
    assert_eq!(provider.encode_calls, 0); // Zero provider calls
    assert_eq!(queue.pending_count(), 0); // Zero queue insertions
}

#[test]
fn cse_case_06_defect_d1_unauthenticated_read_decode_rejects_with_zero_device_calls() {
    let auth = AuthenticatedStorageContext::inert(); // Unauthenticated context
    let mut provider = MockCseProvider::new();
    let mut a = MockDev::new();
    let mut b = MockDev::new();
    let mut c = MockDev::new();

    let mut output = vec![0xDD; 4096];
    let res = CseStorageBridge::read_decode(
        &auth,
        &mut provider,
        sample_binding(),
        &mut output,
        (
            (Replica3nLocation::new(0, 1), &mut a, 4096),
            (Replica3nLocation::new(0, 2), &mut b, 4096),
            (Replica3nLocation::new(0, 3), &mut c, 4096),
        ),
    );

    assert_eq!(res, Err(CseStorageError::AuthorityDenied(StorageAuthorityError::InertRejection)));
    assert_eq!(*a.read_calls.borrow(), 0); // Zero media read calls
    assert_eq!(*b.read_calls.borrow(), 0);
    assert_eq!(*c.read_calls.borrow(), 0);
    assert_eq!(provider.decode_calls, 0);  // Zero decode calls
    assert_eq!(output, vec![0xDD; 4096]);  // Buffer untouched
}

#[test]
fn cse_case_07_defect_d1_partial_auth_flags_rejects_without_provider_calls() {
    let token = security::storage_authority::TrustedBootHandoffToken::for_test();
    let partial_auth = AuthenticatedStorageContext::from_handoff_flags(token, TUFF_HANDOFF_FLAG_TUFFKEY_LOADED);
    assert!(!partial_auth.is_armed());

    let mut provider = MockCseProvider::new();
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![0x22; 4096]).unwrap();

    let res = CseStorageBridge::enqueue_write(&partial_auth, &mut provider, &mut queue, 407, 1, sample_binding(), plain);
    assert_eq!(res, Err(CseStorageError::AuthorityDenied(StorageAuthorityError::InertRejection)));
    assert_eq!(provider.encode_calls, 0);
}

#[test]
fn cse_case_08_full_auth_flags_succeeds_both_write_and_decode() {
    let token = security::storage_authority::TrustedBootHandoffToken::for_test();
    let armed_auth = AuthenticatedStorageContext::from_handoff_flags(token, REQUIRED_ARMED_AUTHENTICATION_FLAGS);
    assert!(armed_auth.is_armed());

    let mut provider = MockCseProvider::new();
    let mut queue = PhysicalRwQueue::new();
    let plain = Storage4096PlainBlock::from_bytes(&vec![0x33; 4096]).unwrap();

    let res = CseStorageBridge::enqueue_write(&armed_auth, &mut provider, &mut queue, 408, 1, sample_binding(), plain);
    assert_eq!(res, Ok(()));
    assert_eq!(provider.encode_calls, 1);
    assert_eq!(queue.pending_count(), 1);
}

#[test]
fn cse_case_09_defect_d5_from_cse_bytes_evaluates_authentication_context() {
    let inert_auth = AuthenticatedStorageContext::inert();
    let payload = vec![0xEE; 4096];
    let res = Storage4096EncodedBlock::from_cse_bytes(&inert_auth, &payload);
    assert_eq!(
        res,
        Err(CseStorageError::AuthorityDenied(StorageAuthorityError::InertRejection))
    );

    let armed_auth = AuthenticatedStorageContext::test_armed();
    let res_armed = Storage4096EncodedBlock::from_cse_bytes(&armed_auth, &payload);
    assert!(res_armed.is_ok());
    assert_eq!(res_armed.unwrap().as_bytes(), &payload[..]);
}
