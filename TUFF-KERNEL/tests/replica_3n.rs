#![cfg(not(target_os = "uefi"))]
extern crate alloc;

pub mod storage {
    pub mod block_device {
        include!("../src/storage/block_device.rs");
    }
    pub mod replica_3n {
        include!("../src/storage/replica_3n.rs");
    }
}

use alloc::vec;
use storage::block_device::BlockDevice;
use storage::replica_3n::{Replica3nRequest, Replica3nStage, Replica3nState};

struct Fake {
    data: [u8; 512],
    fail: Option<Replica3nStage>,
    mismatch: bool,
}
impl Fake {
    fn new() -> Self {
        Self {
            data: [0; 512],
            fail: None,
            mismatch: false,
        }
    }
}
impl BlockDevice for Fake {
    fn block_size(&self) -> u64 {
        512
    }
    fn block_count(&self) -> u64 {
        8192
    }
    fn write_blocks(&mut self, _lba: u64, data: &[u8]) -> Result<(), &'static str> {
        if self.fail == Some(Replica3nStage::Write) {
            return Err("write");
        }
        self.data[..data.len()].copy_from_slice(data);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), &'static str> {
        if self.fail == Some(Replica3nStage::Flush) {
            Err("flush")
        } else {
            Ok(())
        }
    }
    fn read_blocks(&mut self, _lba: u64, data: &mut [u8]) -> Result<(), &'static str> {
        if self.fail == Some(Replica3nStage::Readback) {
            return Err("read");
        }
        data.copy_from_slice(&self.data[..data.len()]);
        if self.mismatch {
            data[0] ^= 1;
        }
        Ok(())
    }
}

fn run(mut devices: [Fake; 3]) -> Replica3nRequest {
    let payload = vec![0x3D; 512];
    let mut request = Replica3nRequest::new();
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    assert!(request
        .verify(
            &payload,
            (&mut left[0], 4096),
            (&mut middle[0], 4096),
            (&mut last[0], 4096)
        )
        .is_ok());
    request
}

#[test]
fn only_three_verified_replicas_complete() {
    assert_eq!(
        run([Fake::new(), Fake::new(), Fake::new()]).state,
        Replica3nState::Completed
    );
    let mut devices = [Fake::new(), Fake::new(), Fake::new()];
    devices[1].fail = Some(Replica3nStage::Flush);
    let mut request = Replica3nRequest::new();
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    assert!(request
        .verify(
            &vec![1; 512],
            (&mut left[0], 4096),
            (&mut middle[0], 4096),
            (&mut last[0], 4096)
        )
        .is_err());
    assert_eq!(request.state, Replica3nState::Failed);
    assert_eq!(request.failure.unwrap().replica, 1);
}

#[test]
fn third_readback_mismatch_fails_whole_request() {
    let mut devices = [Fake::new(), Fake::new(), Fake::new()];
    devices[2].mismatch = true;
    let mut request = Replica3nRequest::new();
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    let result = request.verify(
        &vec![2; 512],
        (&mut left[0], 4096),
        (&mut middle[0], 4096),
        (&mut last[0], 4096),
    );
    assert_eq!(result.unwrap_err().stage, Replica3nStage::Compare);
    assert_eq!(request.state, Replica3nState::Failed);
}

#[test]
fn first_write_failure_fails_without_touching_later_replicas() {
    let mut devices = [Fake::new(), Fake::new(), Fake::new()];
    devices[0].fail = Some(Replica3nStage::Write);
    let mut request = Replica3nRequest::new();
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    let error = request
        .verify(
            &vec![3; 512],
            (&mut left[0], 4096),
            (&mut middle[0], 4096),
            (&mut last[0], 4096),
        )
        .unwrap_err();
    assert_eq!((error.replica, error.stage), (0, Replica3nStage::Write));
    assert_eq!(request.state, Replica3nState::Failed);
    assert_eq!(devices[1].data, [0; 512]);
}

#[test]
fn third_read_failure_fails_after_two_successful_replicas() {
    let mut devices = [Fake::new(), Fake::new(), Fake::new()];
    devices[2].fail = Some(Replica3nStage::Readback);
    let mut request = Replica3nRequest::new();
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    let error = request
        .verify(
            &vec![4; 512],
            (&mut left[0], 4096),
            (&mut middle[0], 4096),
            (&mut last[0], 4096),
        )
        .unwrap_err();
    assert_eq!((error.replica, error.stage), (2, Replica3nStage::Readback));
    assert_eq!(request.state, Replica3nState::Failed);
}
