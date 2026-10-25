use super::block_device::BlockDevice;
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
    pub lba: u64,
    pub completed: bool,
    pub state: QueueState,
    pub failure: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueState {
    Queued,
    InFlight,
    Completed,
    Failed,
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

    pub fn enqueue(&mut self, mut request: PhysicalRwRequest) -> Result<(), &'static str> {
        if request.placement != PlacementCondition::DirectAccess {
            return Err("placement is not implemented");
        }
        request.completed = false;
        request.state = QueueState::Queued;
        request.failure = None;
        serial_println!(
            "TUFF-STORAGE [RW-QUEUE]: Enqueued request {} from issuer {}",
            request.request_id,
            request.issuer_id
        );
        self.requests.push(request);
        Ok(())
    }

    pub fn pending_count(&self) -> usize {
        self.requests
            .iter()
            .filter(|request| request.state == QueueState::Queued)
            .count()
    }

    pub fn process_next<D: BlockDevice>(
        &mut self,
        device: &mut D,
    ) -> Result<Option<u64>, &'static str> {
        if let Some(req) = self
            .requests
            .iter_mut()
            .find(|r| r.state == QueueState::Queued)
        {
            serial_println!(
                "TUFF-STORAGE [RW-QUEUE]: Processing request {} (Type: {:?}, Placement: {:?})",
                req.request_id,
                req.data_type,
                req.placement
            );
            req.state = QueueState::InFlight;
            let result = (|| {
                device.write_blocks(req.lba, &req.payload)?;
                serial_println!("TUFF-STORAGE [RW-QUEUE]: Write complete {}", req.request_id);
                device.flush()?;
                serial_println!("TUFF-STORAGE [RW-QUEUE]: Flush complete {}", req.request_id);
                let mut readback = alloc::vec![0u8; req.payload.len()];
                device.read_blocks(req.lba, &mut readback)?;
                serial_println!(
                    "TUFF-STORAGE [RW-QUEUE]: Readback complete {}",
                    req.request_id
                );
                if readback != req.payload {
                    return Err("readback mismatch");
                }
                Ok(())
            })();
            if let Err(error) = result {
                req.failure = Some(error);
                req.state = QueueState::Failed;
                return Err(error);
            }
            req.completed = true;
            req.state = QueueState::Completed;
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
