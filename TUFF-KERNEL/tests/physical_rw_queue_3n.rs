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
}

use alloc::vec;
use alloc::vec::Vec;
use std::cell::RefCell;
use storage::block_device::BlockIoDevice;
use storage::physical_rw_queue::{
    DataType, PhysicalIoError, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition,
};
use storage::replica_3n::Replica3nLocation;

struct MockBlockDevice {
    data: RefCell<Vec<u8>>,
    fail_write: bool,
    fail_flush: bool,
    fail_read: bool,
    corrupt_read: bool,
    write_calls: RefCell<usize>,
}

impl MockBlockDevice {
    fn new() -> Self {
        Self {
            data: RefCell::new(vec![0; 8192 * 512]),
            fail_write: false,
            fail_flush: false,
            fail_read: false,
            corrupt_read: false,
            write_calls: RefCell::new(0),
        }
    }
}

impl BlockIoDevice for MockBlockDevice {
    fn write_blocks(&mut self, lba: u64, buf: &[u8]) -> Result<usize, PhysicalIoError> {
        *self.write_calls.borrow_mut() += 1;
        if self.fail_write {
            return Err(PhysicalIoError::WriteFailed);
        }
        let start = (lba as usize) * 512;
        let mut d = self.data.borrow_mut();
        if start + buf.len() > d.len() {
            d.resize(start + buf.len(), 0);
        }
        d[start..start + buf.len()].copy_from_slice(buf);
        Ok(buf.len())
    }

    fn flush_device(&mut self) -> Result<(), PhysicalIoError> {
        if self.fail_flush {
            return Err(PhysicalIoError::FlushFailed);
        }
        Ok(())
    }

    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, PhysicalIoError> {
        if self.fail_read {
            return Err(PhysicalIoError::ReadbackFailed);
        }
        let start = (lba as usize) * 512;
        let d = self.data.borrow();
        if start + buf.len() > d.len() {
            return Err(PhysicalIoError::ReadbackFailed);
        }
        buf.copy_from_slice(&d[start..start + buf.len()]);
        if self.corrupt_read {
            if let Some(first) = buf.first_mut() {
                *first ^= 0xFF;
            }
        }
        Ok(buf.len())
    }
}

fn sample_replicated_request(id: u64) -> PhysicalRwRequest {
    PhysicalRwRequest {
        request_id: id,
        data_type: DataType::UserData,
        issuer_id: 1,
        placement: PlacementCondition::Replicated,
        payload: vec![0xA5; 4096],
        completed: false,
    }
}

fn sample_direct_request(id: u64) -> PhysicalRwRequest {
    PhysicalRwRequest {
        request_id: id,
        data_type: DataType::UserData,
        issuer_id: 1,
        placement: PlacementCondition::DirectAccess,
        payload: vec![0x5A; 512],
        completed: false,
    }
}

fn loc(slot: u16) -> Replica3nLocation {
    Replica3nLocation::new(0, slot)
}

#[test]
fn c2_3n_case_01_successful_three_replica_verification() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(sample_replicated_request(301)).unwrap();

    let mut dev0 = MockBlockDevice::new();
    let mut dev1 = MockBlockDevice::new();
    let mut dev2 = MockBlockDevice::new();

    let res = queue.process_next_replicated(
        (loc(1), &mut dev0, 4096),
        (loc(2), &mut dev1, 4096),
        (loc(3), &mut dev2, 4096),
    );

    assert_eq!(res, Ok(Some(301)));
    assert!(queue.requests()[0].completed);
}

#[test]
fn c2_3n_case_02_duplicate_destination_rejected_without_io() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(sample_replicated_request(302)).unwrap();

    let mut dev0 = MockBlockDevice::new();
    let mut dev1 = MockBlockDevice::new();
    let mut dev2 = MockBlockDevice::new();

    // loc(1) duplicated for replica 0 and replica 1
    let res = queue.process_next_replicated(
        (loc(1), &mut dev0, 4096),
        (loc(1), &mut dev1, 4096),
        (loc(2), &mut dev2, 4096),
    );

    assert_eq!(res, Err(PhysicalIoError::DuplicateDevice { replica: 1 }));
    assert!(!queue.requests()[0].completed);
}

#[test]
fn c2_3n_case_03_single_replica_failure_fails_closed_2_of_3() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(sample_replicated_request(303)).unwrap();

    let mut dev0 = MockBlockDevice::new();
    let mut dev1 = MockBlockDevice::new();
    let mut dev2 = MockBlockDevice::new();
    dev2.fail_write = true; // Replica 2 fails

    let res = queue.process_next_replicated(
        (loc(1), &mut dev0, 4096),
        (loc(2), &mut dev1, 4096),
        (loc(3), &mut dev2, 4096),
    );

    assert_eq!(res, Err(PhysicalIoError::WriteFailed));
    assert!(!queue.requests()[0].completed); // 2/3 is NOT success
}

#[test]
fn c2_3n_case_04_readback_mismatch_prevents_completion() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(sample_replicated_request(304)).unwrap();

    let mut dev0 = MockBlockDevice::new();
    let mut dev1 = MockBlockDevice::new();
    let mut dev2 = MockBlockDevice::new();
    dev1.corrupt_read = true; // Replica 1 returns corrupted byte

    let res = queue.process_next_replicated(
        (loc(1), &mut dev0, 4096),
        (loc(2), &mut dev1, 4096),
        (loc(3), &mut dev2, 4096),
    );

    assert_eq!(res, Err(PhysicalIoError::ReadbackByteMismatch));
    assert!(!queue.requests()[0].completed);
}

#[test]
fn c2_3n_case_05_replicated_payload_must_be_4096_bytes() {
    let mut queue = PhysicalRwQueue::new();
    let mut req = sample_replicated_request(305);
    req.payload.truncate(512); // Invalid size for Replicated
    assert_eq!(queue.enqueue(req), Err("replicated payload must be 4096 bytes"));
}

#[test]
fn c2_3n_case_06_precompleted_request_rejected_at_enqueue() {
    let mut queue = PhysicalRwQueue::new();
    let mut req = sample_replicated_request(306);
    req.completed = true; // Asserting completed prematurely
    assert_eq!(queue.enqueue(req), Err("incoming request asserts completed prematurely"));
}

#[test]
fn c2_3n_case_07_defect_d2_replicated_rejected_from_single_device_path() {
    // D2 Closure: Single-device dispatcher MUST reject Replicated requests without issuing device I/O
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(sample_replicated_request(307)).unwrap();

    let mut dev = MockBlockDevice::new();
    let res = queue.process_next_with_device(&mut dev, 0);

    assert_eq!(res, Err(PhysicalIoError::ReplicatedRequires3nDispatcher));
    assert_eq!(*dev.write_calls.borrow(), 0); // Zero device calls issued
    assert!(!queue.requests()[0].completed); // Remains incomplete
}

#[test]
fn c2_3n_case_08_direct_access_single_device_success() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(sample_direct_request(308)).unwrap();

    let mut dev = MockBlockDevice::new();
    let res = queue.process_next_with_device(&mut dev, 0);

    assert_eq!(res, Ok(Some(308)));
    assert_eq!(*dev.write_calls.borrow(), 1);
    assert!(queue.requests()[0].completed);
}
