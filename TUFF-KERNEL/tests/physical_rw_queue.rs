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
    pub mod physical_rw_queue {
        include!("../src/storage/physical_rw_queue.rs");
    }
    pub mod replica_3n {
        include!("../src/storage/replica_3n.rs");
    }
}

use alloc::vec;
use storage::block_device::BlockDevice;
use storage::physical_rw_queue::{
    DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition, QueueState,
};

struct FakeDevice {
    data: [u8; 512],
    fail_write: bool,
    fail_flush: bool,
    fail_read: bool,
    mismatch: bool,
}
impl FakeDevice {
    fn new() -> Self {
        Self {
            data: [0; 512],
            fail_write: false,
            fail_flush: false,
            fail_read: false,
            mismatch: false,
        }
    }
}
impl BlockDevice for FakeDevice {
    fn block_size(&self) -> u64 {
        512
    }
    fn block_count(&self) -> u64 {
        8192
    }
    fn read_blocks(&mut self, lba: u64, out: &mut [u8]) -> Result<(), &'static str> {
        storage::block_device::validate_range(512, self.block_count(), lba, out.len())?;
        if self.fail_read {
            return Err("read failure");
        }
        out.copy_from_slice(&self.data[..out.len()]);
        if self.mismatch {
            out[0] ^= 1;
        }
        Ok(())
    }
    fn write_blocks(&mut self, lba: u64, input: &[u8]) -> Result<(), &'static str> {
        storage::block_device::validate_range(512, self.block_count(), lba, input.len())?;
        if self.fail_write {
            return Err("write failure");
        }
        self.data[..input.len()].copy_from_slice(input);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), &'static str> {
        if self.fail_flush {
            Err("flush failure")
        } else {
            Ok(())
        }
    }
}

fn request() -> PhysicalRwRequest {
    PhysicalRwRequest {
        request_id: 7,
        data_type: DataType::UserData,
        issuer_id: 1,
        placement: PlacementCondition::DirectAccess,
        payload: vec![0x5A; 512],
        lba: 4096,
        completed: false,
        state: QueueState::Queued,
        failure: None,
        failure_replica: None,
        failure_stage: None,
    }
}

#[test]
fn enqueue_is_not_completion_and_success_requires_all_stages() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(request()).unwrap();
    assert_eq!(queue.pending_count(), 1);
    assert_eq!(queue.process_next(&mut FakeDevice::new()), Ok(Some(7)));
}

#[test]
fn every_failure_stays_failed() {
    for stage in 0..4 {
        let mut device = FakeDevice::new();
        match stage {
            0 => device.fail_write = true,
            1 => device.fail_flush = true,
            2 => device.fail_read = true,
            _ => device.mismatch = true,
        }
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(request()).unwrap();
        assert!(queue.process_next(&mut device).is_err());
    }
}

#[test]
fn unsupported_placement_and_invalid_ranges_are_rejected() {
    let mut queue = PhysicalRwQueue::new();
    let mut req = request();
    req.placement = PlacementCondition::Replicated;
    assert!(queue.enqueue(req).is_err());
    assert!(storage::block_device::validate_range(512, 8192, 8192, 512).is_err());
    assert!(storage::block_device::validate_range(512, 8192, 1, 513).is_err());
}
