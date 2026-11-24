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

    pub fn enqueue(&mut self, request: PhysicalRwRequest) -> Result<(), &'static str> {
        serial_println!(
            "TUFF-STORAGE [RW-QUEUE]: Enqueued request {} from issuer {}",
            request.request_id,
            request.issuer_id
        );
        self.requests.push(request);
        Ok(())
    }

    /// Dispatches the next incomplete request to the provided block I/O device.
    ///
    /// Verifies the full write-flush-readback cycle before declaring success:
    /// 1. Write `payload` to target `lba`.
    /// 2. Check full byte write count.
    /// 3. Issue device flush barrier.
    /// 4. Readback from `lba`.
    /// 5. Byte-by-byte compare readback data against written payload.
    /// 6. Set `completed = true` ONLY if all stages succeed.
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

    pub fn requests(&self) -> &[PhysicalRwRequest] {
        &self.requests
    }
}
