use super::replica_3n::{Replica3nLocation, Replica3nRequest};
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataType {
    KernelImage,
    UserData,
    DatabaseRecord,
    SystemLog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementCondition {
    DirectAccess,
    CachedWriteBack,
    Replicated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalRwRequest {
    pub request_id: u64,
    pub data_type: DataType,
    pub issuer_id: u32,
    pub placement: PlacementCondition,
    pub payload: Vec<u8>,
    pub completed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalIoError {
    BackendUnavailable,
    InvalidRequest,
    WriteFailed,
    PartialWrite { written: usize, expected: usize },
    FlushFailed,
    ReadbackFailed,
    ReadbackByteMismatch,
    DuplicateDevice { replica: u8 },
    ReplicaQuorumFailed { succeeded: usize, required: usize },
    ReplicatedRequires3nDispatcher,
}

pub trait BlockIoDevice {
    fn write_blocks(&mut self, lba: u64, buf: &[u8]) -> Result<usize, PhysicalIoError>;
    fn flush_device(&mut self) -> Result<(), PhysicalIoError>;
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, PhysicalIoError>;
}

pub struct PhysicalRwQueue {
    requests: Vec<PhysicalRwRequest>,
}

impl PhysicalRwQueue {
    pub fn new() -> Self {
        Self {
            requests: Vec::new(),
        }
    }

    /// Enqueues a physical read/write request.
    ///
    /// Validates request invariants before accepting:
    /// 1. Rejects incoming requests claiming `completed == true` (anti-false-completion guard).
    /// 2. If placement is `Replicated`, payload MUST be 4096 bytes (CSE Storage4096 unit).
    /// 3. Rejects duplicate request IDs.
    pub fn enqueue(&mut self, request: PhysicalRwRequest) -> Result<(), &'static str> {
        if request.completed {
            return Err("incoming request asserts completed prematurely");
        }
        if request.placement == PlacementCondition::CachedWriteBack {
            return Err("placement is not implemented");
        }
        if request.placement == PlacementCondition::Replicated && request.payload.len() != 4096 {
            return Err("replicated payload must be 4096 bytes");
        }
        if self
            .requests
            .iter()
            .any(|queued| queued.request_id == request.request_id)
        {
            return Err("duplicate request id");
        }

        serial_println!(
            "TUFF-STORAGE [RW-QUEUE]: Enqueued request {} from issuer {}",
            request.request_id,
            request.issuer_id
        );
        self.requests.push(request);
        Ok(())
    }

    /// Dispatches the next incomplete DirectAccess request to a single block I/O device.
    ///
    /// Defect D2 Guard:
    /// Replicated requests MUST NEVER be processed or completed through the single-device
    /// dispatcher. If the next incomplete request has `PlacementCondition::Replicated`,
    /// it is rejected immediately with `PhysicalIoError::ReplicatedRequires3nDispatcher`
    /// without issuing any device I/O, ensuring single-device partial completion is impossible.
    ///
    /// Verifies the full write-flush-readback cycle before declaring success:
    /// 1. Check placement: reject Replicated or CachedWriteBack.
    /// 2. Write `payload` to target `lba`.
    /// 3. Check full byte write count.
    /// 4. Issue device flush barrier.
    /// 5. Readback from `lba`.
    /// 6. Byte-by-byte compare readback data against written payload.
    /// 7. Set `completed = true` ONLY if all stages succeed.
    ///
    /// If any stage fails, `completed` remains `false`, returning `Err(PhysicalIoError)`.
    pub fn process_next_with_device<D: BlockIoDevice>(
        &mut self,
        device: &mut D,
        lba: u64,
    ) -> Result<Option<u64>, PhysicalIoError> {
        if let Some(req) = self.requests.iter_mut().find(|r| !r.completed) {
            serial_println!(
                "TUFF-STORAGE [RW-QUEUE]: Processing request {} (Type: {:?}, Placement: {:?}, Size: {})",
                req.request_id,
                req.data_type,
                req.placement,
                req.payload.len()
            );

            // D2 Closure: strictly reject Replicated placement in single-device path
            if req.placement == PlacementCondition::Replicated {
                serial_println!(
                    "TUFF-STORAGE [RW-QUEUE]: Request {} placement is Replicated; single-device dispatch rejected",
                    req.request_id
                );
                return Err(PhysicalIoError::ReplicatedRequires3nDispatcher);
            }

            if req.payload.is_empty() {
                return Err(PhysicalIoError::InvalidRequest);
            }

            // Stage 1 & 2: Write blocks and verify full count
            let written = device.write_blocks(lba, &req.payload)?;
            if written != req.payload.len() {
                return Err(PhysicalIoError::PartialWrite {
                    written,
                    expected: req.payload.len(),
                });
            }

            // Stage 3: Flush barrier to durable media
            device.flush_device()?;

            // Stage 4: Readback
            let mut readback_buf = alloc::vec![0u8; req.payload.len()];
            let read_count = device.read_blocks(lba, &mut readback_buf)?;
            if read_count != req.payload.len() {
                return Err(PhysicalIoError::ReadbackFailed);
            }

            // Stage 5: Byte compare
            if readback_buf != req.payload {
                return Err(PhysicalIoError::ReadbackByteMismatch);
            }

            // Stage 6: Mark completed
            req.completed = true;
            serial_println!(
                "TUFF-STORAGE [RW-QUEUE]: Completed request {} with verified write-flush-readback",
                req.request_id
            );
            Ok(Some(req.request_id))
        } else {
            Ok(None)
        }
    }

    /// Dispatches the next incomplete Replicated request across three distinct physical replicas.
    ///
    /// Enforces Physical 3N Integrity:
    /// - Requires 3 independent replica completions (3/3).
    /// - Each replica must independently pass write -> flush -> readback -> byte compare.
    /// - Rejects duplicate replica targets (duplicate bus/slot location).
    /// - 1/3 or 2/3 replica completion is strictly a FAILURE; `completed` remains false.
    /// - Returns `PhysicalIoError::ReplicaQuorumFailed` or underlying `PhysicalIoError`.
    pub fn process_next_replicated<D0: BlockIoDevice, D1: BlockIoDevice, D2: BlockIoDevice>(
        &mut self,
        replica0: (Replica3nLocation, &mut D0, u64),
        replica1: (Replica3nLocation, &mut D1, u64),
        replica2: (Replica3nLocation, &mut D2, u64),
    ) -> Result<Option<u64>, PhysicalIoError> {
        let Some(index) = self.requests.iter().position(|r| {
            !r.completed && r.placement == PlacementCondition::Replicated
        }) else {
            return Ok(None);
        };

        let request = &mut self.requests[index];
        let mut verifier = Replica3nRequest::new();
        let result = verifier.verify(
            &request.payload,
            replica0,
            replica1,
            replica2,
        );

        match result {
            Ok(()) => {
                request.completed = true;
                serial_println!(
                    "TUFF-STORAGE [RW-QUEUE]: Completed 3N replicated request {}",
                    request.request_id
                );
                Ok(Some(request.request_id))
            }
            Err(error) => {
                // Completed remains false on failure (fail-closed)
                serial_println!(
                    "TUFF-STORAGE [RW-QUEUE]: 3N replicated request {} failed at replica {} stage {:?}",
                    request.request_id,
                    error.replica,
                    error.stage
                );
                Err(error.io_error)
            }
        }
    }

    /// Legacy / unbacked processing entrypoint:
    /// Fails closed with `BackendUnavailable` whenever an uncompleted request exists,
    /// eliminating unconditional `completed = true` false completion.
    pub fn process_next(&mut self) -> Result<Option<u64>, &'static str> {
        if self.requests.iter().any(|r| !r.completed) {
            Err("physical block I/O backend unavailable")
        } else {
            Ok(None)
        }
    }

    pub fn pending_count(&self) -> usize {
        self.requests.iter().filter(|r| !r.completed).count()
    }

    pub fn requests(&self) -> &[PhysicalRwRequest] {
        &self.requests
    }
}
