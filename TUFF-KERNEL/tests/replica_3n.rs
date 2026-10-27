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
use storage::replica_3n::{
    Replica3nLocation, Replica3nReadError, Replica3nRequest, Replica3nStage, Replica3nState,
};

struct Fake {
    data: [u8; 512],
    fail: Option<Replica3nStage>,
    mismatch: bool,
    writes: usize,
    reads: usize,
}
impl Fake {
    fn new() -> Self {
        Self {
            data: [0; 512],
            fail: None,
            mismatch: false,
            writes: 0,
            reads: 0,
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
        self.writes += 1;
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
        self.reads += 1;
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

struct LargeFake {
    data: [u8; 4096],
    fail_read: bool,
    mismatch_at: Option<usize>,
}

impl LargeFake {
    fn new() -> Self {
        Self {
            data: [0; 4096],
            fail_read: false,
            mismatch_at: None,
        }
    }
}

impl BlockDevice for LargeFake {
    fn block_size(&self) -> u64 {
        512
    }
    fn block_count(&self) -> u64 {
        131072
    }
    fn write_blocks(&mut self, _lba: u64, data: &[u8]) -> Result<(), &'static str> {
        self.data.copy_from_slice(data);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), &'static str> {
        Ok(())
    }
    fn read_blocks(&mut self, _lba: u64, data: &mut [u8]) -> Result<(), &'static str> {
        if self.fail_read {
            return Err("read");
        }
        data.copy_from_slice(&self.data);
        if let Some(index) = self.mismatch_at {
            data[index] ^= 1;
        }
        Ok(())
    }
}

fn verify_read(devices: &mut [Fake; 3], output: &mut [u8]) -> Result<(), Replica3nReadError> {
    let payload = vec![0x3D; 512];
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    Replica3nRequest::verify_read(
        &payload,
        output,
        (Replica3nLocation::new(0, 1), &mut left[0], 4096),
        (Replica3nLocation::new(0, 2), &mut middle[0], 4096),
        (Replica3nLocation::new(0, 3), &mut last[0], 4096),
    )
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

#[test]
fn persistent_read_requires_three_matching_replicas_and_preserves_output_on_failure() {
    let mut devices = [Fake::new(), Fake::new(), Fake::new()];
    for device in &mut devices {
        device.data = [0x3D; 512];
    }
    let mut output = [0xA5; 512];
    assert!(verify_read(&mut devices, &mut output).is_ok());
    assert_eq!(output, [0x3D; 512]);
    assert_eq!(devices.map(|device| device.writes), [0, 0, 0]);

    for index in 0..3 {
        let mut devices = [Fake::new(), Fake::new(), Fake::new()];
        for device in &mut devices {
            device.data = [0x3D; 512];
        }
        devices[index].mismatch = true;
        let mut output = [0xA5; 512];
        assert!(matches!(
            verify_read(&mut devices, &mut output),
            Err(Replica3nReadError::ReplicaMismatch { .. })
        ));
        assert_eq!(output, [0xA5; 512]);
        assert_eq!(devices.map(|device| device.writes), [0, 0, 0]);
    }
}

#[test]
fn persistent_read_propagates_each_read_failure_without_repair() {
    for index in 0..3 {
        let mut devices = [Fake::new(), Fake::new(), Fake::new()];
        for device in &mut devices {
            device.data = [0x3D; 512];
        }
        devices[index].fail = Some(Replica3nStage::Readback);
        let mut output = [0xA5; 512];
        assert!(matches!(
            verify_read(&mut devices, &mut output),
            Err(Replica3nReadError::ReplicaIoFailure { .. })
        ));
        assert_eq!(output, [0xA5; 512]);
        assert_eq!(devices.map(|device| device.writes), [0, 0, 0]);
    }
}

#[test]
fn persistent_read_rejects_duplicate_devices() {
    let mut devices = [Fake::new(), Fake::new(), Fake::new()];
    let payload = vec![0x3D; 512];
    let mut output = [0xA5; 512];
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    let result = Replica3nRequest::verify_read(
        &payload,
        &mut output,
        (Replica3nLocation::new(0, 1), &mut left[0], 4096),
        (Replica3nLocation::new(0, 1), &mut middle[0], 4096),
        (Replica3nLocation::new(0, 3), &mut last[0], 4096),
    );
    assert_eq!(
        result,
        Err(Replica3nReadError::DuplicateDevice { replica: 1 })
    );
    assert_eq!(output, [0xA5; 512]);
}

#[test]
fn storage4096_write_read_and_boundary_contract() {
    let payload = vec![0xA7; 4096];
    let mut devices = [LargeFake::new(), LargeFake::new(), LargeFake::new()];
    let mut request = Replica3nRequest::new();
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    assert!(request
        .verify(
            &payload,
            (&mut left[0], 4096),
            (&mut middle[0], 4096),
            (&mut last[0], 4096),
        )
        .is_ok());
    assert_eq!(request.state, Replica3nState::Completed);
    assert!(storage::block_device::validate_range(512, 131072, 131064, 4096).is_ok());
    assert!(storage::block_device::validate_range(512, 131072, 131065, 4096).is_err());
    assert!(storage::block_device::validate_range(512, u64::MAX, u64::MAX, 4096).is_err());
}

#[test]
fn storage4096_read_detects_first_middle_last_byte_and_preserves_output() {
    for mismatch_at in [0, 2048, 4095] {
        let mut devices = [LargeFake::new(), LargeFake::new(), LargeFake::new()];
        for device in &mut devices {
            device.data = [0xA7; 4096];
        }
        devices[1].mismatch_at = Some(mismatch_at);
        let payload = vec![0xA7; 4096];
        let mut output = [0x5A; 4096];
        let (left, right) = devices.split_at_mut(1);
        let (middle, last) = right.split_at_mut(1);
        let result = Replica3nRequest::verify_read(
            &payload,
            &mut output,
            (Replica3nLocation::new(1, 1), &mut left[0], 4096),
            (Replica3nLocation::new(1, 2), &mut middle[0], 4096),
            (Replica3nLocation::new(1, 3), &mut last[0], 4096),
        );
        assert_eq!(
            result,
            Err(Replica3nReadError::ReplicaMismatch { replica: 1 })
        );
        assert_eq!(output, [0x5A; 4096]);
    }
}

#[test]
fn storage4096_read_error_is_not_repaired() {
    let payload = vec![0xA7; 4096];
    let mut devices = [LargeFake::new(), LargeFake::new(), LargeFake::new()];
    for device in &mut devices {
        device.data = [0xA7; 4096];
    }
    devices[2].fail_read = true;
    let mut output = [0x5A; 4096];
    let (left, right) = devices.split_at_mut(1);
    let (middle, last) = right.split_at_mut(1);
    assert!(matches!(
        Replica3nRequest::verify_read(
            &payload,
            &mut output,
            (Replica3nLocation::new(2, 1), &mut left[0], 4096),
            (Replica3nLocation::new(2, 2), &mut middle[0], 4096),
            (Replica3nLocation::new(2, 3), &mut last[0], 4096),
        ),
        Err(Replica3nReadError::ReplicaIoFailure { replica: 2, .. })
    ));
    assert_eq!(output, [0x5A; 4096]);
}
