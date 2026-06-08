use crate::gpu::contract::{GpgpuCompletionDescriptor, GpgpuRequestDescriptor};

pub const RING_CAPACITY: usize = 128;

pub struct GpgpuRequestRing {
    data: [GpgpuRequestDescriptor; RING_CAPACITY],
    head: usize,
    tail: usize,
}

impl GpgpuRequestRing {
    pub const fn new() -> Self {
        Self {
            data: [GpgpuRequestDescriptor {
                request_id: 0,
                workload: crate::gpu::contract::GpuWorkloadClass::AuditScan,
                payload_addr: 0,
                payload_len: 0,
                flags: 0,
                policy_epoch: 0,
            }; RING_CAPACITY],
            head: 0,
            tail: 0,
        }
    }

    pub fn is_full(&self) -> bool {
        (self.tail + 1) % RING_CAPACITY == self.head
    }

    pub fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    pub fn push(&mut self, req: GpgpuRequestDescriptor) -> Result<(), ()> {
        if self.is_full() {
            return Err(());
        }
        self.data[self.tail] = req;
        self.tail = (self.tail + 1) % RING_CAPACITY;
        Ok(())
    }

    pub fn pop(&mut self) -> Option<GpgpuRequestDescriptor> {
        if self.is_empty() {
            return None;
        }
        let req = self.data[self.head];
        self.head = (self.head + 1) % RING_CAPACITY;
        Some(req)
    }
}

pub struct GpgpuCompletionRing {
    data: [GpgpuCompletionDescriptor; RING_CAPACITY],
    head: usize,
    tail: usize,
}

impl GpgpuCompletionRing {
    pub const fn new() -> Self {
        Self {
            data: [GpgpuCompletionDescriptor {
                request_id: 0,
                path: crate::gpu::contract::GpuExecutionPath::CpuFallback,
                processed_bytes: 0,
                processed_items: 0,
                status: 0,
                fallback_reason: crate::gpu::contract::GPGPU_FALLBACK_REASON_NONE,
            }; RING_CAPACITY],
            head: 0,
            tail: 0,
        }
    }

    pub fn is_full(&self) -> bool {
        (self.tail + 1) % RING_CAPACITY == self.head
    }

    pub fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    pub fn push(&mut self, desc: GpgpuCompletionDescriptor) -> Result<(), ()> {
        if self.is_full() {
            return Err(());
        }
        self.data[self.tail] = desc;
        self.tail = (self.tail + 1) % RING_CAPACITY;
        Ok(())
    }

    pub fn pop(&mut self) -> Option<GpgpuCompletionDescriptor> {
        if self.is_empty() {
            return None;
        }
        let desc = self.data[self.head];
        self.head = (self.head + 1) % RING_CAPACITY;
        Some(desc)
    }
}
