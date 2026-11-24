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

#[cfg(test)]
mod tests {
    use super::storage::physical_rw_queue::{
        BlockIoDevice, DataType, PhysicalIoError, PhysicalRwQueue, PhysicalRwRequest,
        PlacementCondition,
    };
    use alloc::vec;
    use alloc::vec::Vec;
    use std::cell::RefCell;

    // Test-double block device: labelled HOST_TEST_ONLY
    struct MockBlockIoDevice {
        pub media: RefCell<Vec<u8>>,
        pub write_calls: RefCell<usize>,
        pub flush_calls: RefCell<usize>,
        pub read_calls: RefCell<usize>,
        pub call_sequence: RefCell<Vec<&'static str>>,
        pub inject_write_error: bool,
        pub inject_partial_write: bool,
        pub inject_flush_error: bool,
        pub inject_read_error: bool,
        pub inject_read_corrupt: bool,
    }

    impl MockBlockIoDevice {
        fn new() -> Self {
            Self {
                media: RefCell::new(vec![0u8; 4096]),
                write_calls: RefCell::new(0),
                flush_calls: RefCell::new(0),
                read_calls: RefCell::new(0),
                call_sequence: RefCell::new(Vec::new()),
                inject_write_error: false,
                inject_partial_write: false,
                inject_flush_error: false,
                inject_read_error: false,
                inject_read_corrupt: false,
            }
        }
    }

    impl BlockIoDevice for MockBlockIoDevice {
        fn write_blocks(&mut self, lba: u64, buf: &[u8]) -> Result<usize, PhysicalIoError> {
            *self.write_calls.borrow_mut() += 1;
            self.call_sequence.borrow_mut().push("write");
            if self.inject_write_error {
                return Err(PhysicalIoError::WriteFailed);
            }
            if self.inject_partial_write {
                let partial = buf.len() / 2;
                let offset = (lba * 512) as usize;
                self.media.borrow_mut()[offset..offset + partial].copy_from_slice(&buf[..partial]);
                return Ok(partial);
            }
            let offset = (lba * 512) as usize;
            if offset + buf.len() > self.media.borrow().len() {
                self.media.borrow_mut().resize(offset + buf.len(), 0);
            }
            self.media.borrow_mut()[offset..offset + buf.len()].copy_from_slice(buf);
            Ok(buf.len())
        }

        fn flush_device(&mut self) -> Result<(), PhysicalIoError> {
            *self.flush_calls.borrow_mut() += 1;
            self.call_sequence.borrow_mut().push("flush");
            if self.inject_flush_error {
                return Err(PhysicalIoError::FlushFailed);
            }
            Ok(())
        }

        fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, PhysicalIoError> {
            *self.read_calls.borrow_mut() += 1;
            self.call_sequence.borrow_mut().push("read");
            if self.inject_read_error {
                return Err(PhysicalIoError::ReadbackFailed);
            }
            let offset = (lba * 512) as usize;
            if offset + buf.len() > self.media.borrow().len() {
                return Err(PhysicalIoError::ReadbackFailed);
            }
            buf.copy_from_slice(&self.media.borrow()[offset..offset + buf.len()]);
            if self.inject_read_corrupt {
                if let Some(first) = buf.first_mut() {
                    *first ^= 0xFF; // corrupt one byte
                }
            }
            Ok(buf.len())
        }
    }

    fn sample_request(id: u64, payload: Vec<u8>) -> PhysicalRwRequest {
        PhysicalRwRequest {
            request_id: id,
            data_type: DataType::UserData,
            issuer_id: 1,
            placement: PlacementCondition::DirectAccess,
            payload,
            completed: false,
        }
    }

    #[test]
    fn c2_case_01_successful_write_flush_readback_sequence() {
        // HOST_TEST_ONLY: Verifies exact Write -> Flush -> Readback execution order and completion
        let mut queue = PhysicalRwQueue::new();
        queue
            .enqueue(sample_request(101, vec![1, 2, 3, 4, 5]))
            .unwrap();
        let mut dev = MockBlockIoDevice::new();

        let res = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res, Ok(Some(101)));
        assert_eq!(*dev.write_calls.borrow(), 1);
        assert_eq!(*dev.flush_calls.borrow(), 1);
        assert_eq!(*dev.read_calls.borrow(), 1);
        assert_eq!(*dev.call_sequence.borrow(), vec!["write", "flush", "read"]);
        assert!(queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_02_write_failure_aborts_without_flush_or_readback() {
        // HOST_TEST_ONLY: Write failure halts execution; no flush, no readback, completed=false
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(sample_request(102, vec![1, 2, 3])).unwrap();
        let mut dev = MockBlockIoDevice::new();
        dev.inject_write_error = true;

        let res = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res, Err(PhysicalIoError::WriteFailed));
        assert_eq!(*dev.write_calls.borrow(), 1);
        assert_eq!(*dev.flush_calls.borrow(), 0);
        assert_eq!(*dev.read_calls.borrow(), 0);
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_03_partial_write_aborts_without_completion() {
        // HOST_TEST_ONLY: Partial write detected; no flush or readback, completed=false
        let mut queue = PhysicalRwQueue::new();
        queue
            .enqueue(sample_request(103, vec![1, 2, 3, 4]))
            .unwrap();
        let mut dev = MockBlockIoDevice::new();
        dev.inject_partial_write = true;

        let res = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(
            res,
            Err(PhysicalIoError::PartialWrite {
                written: 2,
                expected: 4
            })
        );
        assert_eq!(*dev.write_calls.borrow(), 1);
        assert_eq!(*dev.flush_calls.borrow(), 0);
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_04_flush_failure_prevents_durable_success() {
        // HOST_TEST_ONLY: Write succeeded, but Flush failed; completed remains false
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(sample_request(104, vec![7, 8, 9])).unwrap();
        let mut dev = MockBlockIoDevice::new();
        dev.inject_flush_error = true;

        let res = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res, Err(PhysicalIoError::FlushFailed));
        assert_eq!(*dev.write_calls.borrow(), 1);
        assert_eq!(*dev.flush_calls.borrow(), 1);
        assert_eq!(*dev.read_calls.borrow(), 0);
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_05_readback_failure_prevents_completion() {
        // HOST_TEST_ONLY: Write and Flush succeeded, Readback failed; completed remains false
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(sample_request(105, vec![10, 20])).unwrap();
        let mut dev = MockBlockIoDevice::new();
        dev.inject_read_error = true;

        let res = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res, Err(PhysicalIoError::ReadbackFailed));
        assert_eq!(*dev.write_calls.borrow(), 1);
        assert_eq!(*dev.flush_calls.borrow(), 1);
        assert_eq!(*dev.read_calls.borrow(), 1);
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_06_readback_byte_mismatch_prevents_completion() {
        // HOST_TEST_ONLY: Write/Flush/Readback done, but corrupted byte detected; completed=false
        let mut queue = PhysicalRwQueue::new();
        queue
            .enqueue(sample_request(106, vec![0xAA, 0xBB, 0xCC]))
            .unwrap();
        let mut dev = MockBlockIoDevice::new();
        dev.inject_read_corrupt = true;

        let res = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res, Err(PhysicalIoError::ReadbackByteMismatch));
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_07_unavailable_backend_fails_closed_without_completed() {
        // HOST_TEST_ONLY: Legacy process_next without hardware device fails closed
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(sample_request(107, vec![1, 2])).unwrap();

        let res = queue.process_next();
        assert!(res.is_err());
        assert_eq!(res.unwrap_err(), "physical block I/O backend unavailable");
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_08_invalid_empty_request_rejected_without_io() {
        // HOST_TEST_ONLY: Empty payload rejected immediately; no device calls
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(sample_request(108, vec![])).unwrap();
        let mut dev = MockBlockIoDevice::new();

        let res = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res, Err(PhysicalIoError::InvalidRequest));
        assert_eq!(*dev.write_calls.borrow(), 0);
        assert!(!queue.requests()[0].completed);
    }

    #[test]
    fn c2_case_09_repeated_processing_of_completed_request_returns_none() {
        // HOST_TEST_ONLY: Once completed, queue returns None and does not re-issue I/O
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(sample_request(109, vec![1, 2, 3])).unwrap();
        let mut dev = MockBlockIoDevice::new();

        let res1 = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res1, Ok(Some(109)));

        let res2 = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res2, Ok(None));
        assert_eq!(*dev.write_calls.borrow(), 1); // Not called again
    }

    #[test]
    fn c2_case_10_multiple_requests_independent_failure_and_success() {
        // HOST_TEST_ONLY: Multiple requests in queue; first fails, second can succeed
        let mut queue = PhysicalRwQueue::new();
        queue.enqueue(sample_request(201, vec![1, 1])).unwrap();
        queue.enqueue(sample_request(202, vec![2, 2])).unwrap();
        let mut dev = MockBlockIoDevice::new();

        // 1. Process req 201 with injected error
        dev.inject_write_error = true;
        let res1 = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res1, Err(PhysicalIoError::WriteFailed));
        assert!(!queue.requests()[0].completed);

        // 2. Clear error, retry req 201 -> succeeds
        dev.inject_write_error = false;
        let res2 = queue.process_next_with_device(&mut dev, 0);
        assert_eq!(res2, Ok(Some(201)));
        assert!(queue.requests()[0].completed);

        // 3. Process req 202 -> succeeds
        let res3 = queue.process_next_with_device(&mut dev, 1);
        assert_eq!(res3, Ok(Some(202)));
        assert!(queue.requests()[1].completed);
    }
}
