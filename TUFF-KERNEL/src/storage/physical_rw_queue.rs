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

#[derive(Debug, Clone)]
pub struct PhysicalRwRequest {
    pub request_id: u64,
    pub data_type: DataType,
    pub issuer_id: u32,
    pub placement: PlacementCondition,
    pub payload: Vec<u8>,
    pub completed: bool,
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

    pub fn process_next(&mut self) -> Result<Option<u64>, &'static str> {
        if let Some(req) = self.requests.iter_mut().find(|r| !r.completed) {
            serial_println!(
                "TUFF-STORAGE [RW-QUEUE]: Processing request {} (Type: {:?}, Placement: {:?})",
                req.request_id,
                req.data_type,
                req.placement
            );
            req.completed = true;
            serial_println!(
                "TUFF-STORAGE [RW-QUEUE]: Completed request {}",
                req.request_id
            );
            Ok(Some(req.request_id))
        } else {
            Ok(None)
        }
    }
}
