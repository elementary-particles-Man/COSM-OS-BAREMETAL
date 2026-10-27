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
use storage::block_device::BlockDevice;
use storage::physical_rw_queue::{
    DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition, QueueState,
};
use storage::replica_3n::Replica3nLocation;

struct Device {
    data: Vec<u8>,
    fail: Option<&'static str>,
}
impl Device {
    fn new() -> Self {
        Self {
            data: vec![0; 8192 * 512],
            fail: None,
        }
    }
}
impl BlockDevice for Device {
    fn block_size(&self) -> u64 {
        512
    }
    fn block_count(&self) -> u64 {
        8192
    }
    fn read_blocks(&mut self, lba: u64, out: &mut [u8]) -> Result<(), &'static str> {
        if let Some(error) = self.fail {
            return Err(error);
        }
        let start = (lba as usize) * 512;
        out.copy_from_slice(&self.data[start..start + out.len()]);
        Ok(())
    }
    fn write_blocks(&mut self, lba: u64, input: &[u8]) -> Result<(), &'static str> {
        if let Some(error) = self.fail {
            return Err(error);
        }
        let start = (lba as usize) * 512;
        self.data[start..start + input.len()].copy_from_slice(input);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), &'static str> {
        self.fail.map_or(Ok(()), Err)
    }
}

fn request(id: u64) -> PhysicalRwRequest {
    PhysicalRwRequest {
        request_id: id,
        data_type: DataType::UserData,
        issuer_id: 1,
        placement: PlacementCondition::Replicated,
        payload: vec![0xA5; 4096],
        lba: 4096,
        completed: false,
        state: QueueState::Queued,
        failure: None,
        failure_replica: None,
        failure_stage: None,
    }
}
fn location(n: u16) -> Replica3nLocation {
    Replica3nLocation::new(0, n)
}

#[test]
fn queue_completes_only_after_three_replica_verification() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(request(1)).unwrap();
    let mut a = Device::new();
    let mut b = Device::new();
    let mut c = Device::new();
    assert_eq!(
        queue.process_next_replicated(
            (&mut a, location(1), 4096),
            (&mut b, location(2), 4096),
            (&mut c, location(3), 4096)
        ),
        Ok(Some(1))
    );
}

#[test]
fn replica_failure_is_failed_and_duplicate_is_not_dispatched() {
    let mut queue = PhysicalRwQueue::new();
    queue.enqueue(request(2)).unwrap();
    assert!(queue.enqueue(request(2)).is_err());
    let mut a = Device::new();
    let mut b = Device::new();
    b.fail = Some("write failure");
    let mut c = Device::new();
    assert!(queue
        .process_next_replicated(
            (&mut a, location(1), 4096),
            (&mut b, location(2), 4096),
            (&mut c, location(3), 4096)
        )
        .is_err());
    assert_eq!(
        queue.process_next_replicated(
            (&mut a, location(1), 4096),
            (&mut b, location(2), 4096),
            (&mut c, location(3), 4096)
        ),
        Ok(None)
    );
}

#[test]
fn replicated_payload_must_be_storage4096() {
    let mut queue = PhysicalRwQueue::new();
    let mut req = request(3);
    req.payload.truncate(512);
    assert!(queue.enqueue(req).is_err());
}
