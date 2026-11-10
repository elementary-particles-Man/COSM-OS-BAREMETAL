//! TUFF-SSDGd: bounded, authority-free storage delivery helpers.
use super::physical_rw_queue::{
    DataType, PhysicalRwQueue, PhysicalRwRequest, PlacementCondition, QueueState,
};
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageClass {
    RamOnly0N,
    PersistentContent,
    MandatoryMetadata,
    DerivedCache,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WriteObserver {
    pub logical_write_count: u64,
    pub logical_write_bytes: u64,
    pub physical_write_count: u64,
    pub physical_write_bytes: u64,
    pub flush_count: u64,
    pub io_errors: u64,
    pub coalesced_write_count: u64,
}

impl WriteObserver {
    pub fn logical_write(&mut self, bytes: usize) {
        self.logical_write_count += 1;
        self.logical_write_bytes += bytes as u64;
    }
    pub fn physical_write(&mut self, bytes: usize) {
        self.physical_write_count += 1;
        self.physical_write_bytes += bytes as u64;
    }
    pub fn flush(&mut self) {
        self.flush_count += 1;
    }
    pub fn error(&mut self) {
        self.io_errors += 1;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SsdgError {
    NotRamOnly,
    OutOfMemory,
    DuplicateRequest,
    OrderingViolation,
    ChunkAlignment,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoalescibleWrite {
    pub request_id: u64,
    pub transaction_id: u64,
    pub security_domain: u32,
    pub lba: u64,
    pub payload: Vec<u8>,
    pub barrier_before: bool,
    pub barrier_after: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WriteCoalescer;

impl WriteCoalescer {
    pub fn coalesce(
        &self,
        writes: &[CoalescibleWrite],
    ) -> Result<Vec<CoalescibleWrite>, SsdgError> {
        let mut output = Vec::new();
        for write in writes {
            if write.payload.is_empty() || write.payload.len() % 4096 != 0 {
                return Err(SsdgError::ChunkAlignment);
            }
            let can_merge = output
                .last()
                .map(|previous: &CoalescibleWrite| {
                    previous.transaction_id == write.transaction_id
                        && previous.security_domain == write.security_domain
                        && !previous.barrier_after
                        && !write.barrier_before
                        && previous.lba + (previous.payload.len() as u64 / 512) == write.lba
                })
                .unwrap_or(false);
            if can_merge {
                let previous = output.last_mut().unwrap();
                previous.payload.extend_from_slice(&write.payload);
                previous.barrier_after = write.barrier_after;
            } else {
                output.push(write.clone());
            }
        }
        Ok(output)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RamOnly0N {
    capacity: usize,
    entries: Vec<(u64, Vec<u8>)>,
}

impl Default for RamOnly0N {
    fn default() -> Self {
        Self::new(0)
    }
}

impl RamOnly0N {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            entries: Vec::new(),
        }
    }
    pub fn put(&mut self, id: u64, payload: Vec<u8>) -> Result<(), SsdgError> {
        if self.entries.iter().any(|(existing, _)| *existing == id) {
            return Err(SsdgError::DuplicateRequest);
        }
        let used: usize = self.entries.iter().map(|(_, value)| value.len()).sum();
        if used.saturating_add(payload.len()) > self.capacity {
            return Err(SsdgError::OutOfMemory);
        }
        self.entries.push((id, payload));
        Ok(())
    }
    pub fn take(&mut self, id: u64) -> Option<Vec<u8>> {
        let index = self
            .entries
            .iter()
            .position(|(existing, _)| *existing == id)?;
        Some(self.entries.remove(index).1)
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedWrite {
    pub request_id: u64,
    pub transaction_id: u64,
    pub security_domain: u32,
    pub lba: u64,
    pub payload: Vec<u8>,
    pub completed: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PersistentStager {
    writes: Vec<StagedWrite>,
}

impl PersistentStager {
    pub fn stage(&mut self, write: StagedWrite) -> Result<(), SsdgError> {
        if self
            .writes
            .iter()
            .any(|item| item.request_id == write.request_id)
        {
            return Err(SsdgError::DuplicateRequest);
        }
        self.writes.push(write);
        Ok(())
    }
    pub fn mark_complete(&mut self, request_id: u64) -> Result<(), SsdgError> {
        let item = self
            .writes
            .iter_mut()
            .find(|item| item.request_id == request_id)
            .ok_or(SsdgError::OrderingViolation)?;
        item.completed = true;
        Ok(())
    }
    pub fn pending(&self) -> usize {
        self.writes.iter().filter(|item| !item.completed).count()
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct IntegrityOrderingGuard {
    barrier_epoch: u64,
    completed_epoch: u64,
    read_only: bool,
}

impl IntegrityOrderingGuard {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn barrier(&mut self) {
        self.barrier_epoch += 1;
    }
    pub fn complete(&mut self) {
        self.completed_epoch = self.barrier_epoch;
    }
    pub fn allow_success(&self) -> bool {
        !self.read_only && self.completed_epoch == self.barrier_epoch
    }
    pub fn enter_read_only(&mut self) {
        self.read_only = true;
    }
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HealthObserver;

impl HealthObserver {
    pub fn unsupported() -> Self {
        Self
    }
    pub fn read(&self) -> Result<(), &'static str> {
        Err("Unsupported")
    }
}

#[derive(Debug, Default)]
pub struct SsdgSubsystem {
    pub observer: WriteObserver,
    pub ram_only: RamOnly0N,
    pub stager: PersistentStager,
    pub ordering: IntegrityOrderingGuard,
    pub health: HealthObserver,
    pub coalescer: WriteCoalescer,
}

impl SsdgSubsystem {
    pub fn new(ram_capacity: usize) -> Self {
        Self {
            ram_only: RamOnly0N::new(ram_capacity),
            ..Self::default()
        }
    }
    pub fn stage_persistent(&mut self, write: StagedWrite) -> Result<(), SsdgError> {
        self.observer.logical_write(write.payload.len());
        self.stager.stage(write)
    }
    pub fn record_physical_completion(&mut self, bytes: usize) {
        self.observer.physical_write(bytes);
        self.observer.flush();
    }

    pub fn coalesce_persistent(
        &mut self,
        writes: &[CoalescibleWrite],
    ) -> Result<Vec<CoalescibleWrite>, SsdgError> {
        let result = self.coalescer.coalesce(writes)?;
        if result.len() < writes.len() {
            self.observer.coalesced_write_count += (writes.len() - result.len()) as u64;
        }
        Ok(result)
    }

    pub fn dispatch_coalesced(
        &mut self,
        writes: &[CoalescibleWrite],
        data_type: DataType,
        issuer_id: u32,
        queue: &mut PhysicalRwQueue,
    ) -> Result<usize, SsdgError> {
        let coalesced = self.coalesce_persistent(writes)?;
        for write in &coalesced {
            queue
                .enqueue(PhysicalRwRequest {
                    request_id: write.request_id,
                    data_type,
                    issuer_id,
                    placement: PlacementCondition::DirectAccess,
                    payload: write.payload.clone(),
                    lba: write.lba,
                    completed: false,
                    state: QueueState::Queued,
                    failure: None,
                    failure_replica: None,
                    failure_stage: None,
                })
                .map_err(|_| SsdgError::OrderingViolation)?;
        }
        Ok(coalesced.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    #[test]
    fn ram_only_never_spills_and_is_bounded() {
        let mut ram = RamOnly0N::new(4);
        assert!(ram.put(1, vec![1, 2, 3, 4]).is_ok());
        assert_eq!(ram.put(2, vec![5]), Err(SsdgError::OutOfMemory));
        assert_eq!(ram.len(), 1);
    }
    #[test]
    fn guard_requires_barrier_completion() {
        let mut guard = IntegrityOrderingGuard::new();
        guard.barrier();
        assert!(!guard.allow_success());
        guard.complete();
        assert!(guard.allow_success());
        guard.enter_read_only();
        assert!(!guard.allow_success());
    }

    #[test]
    fn coalesces_only_same_transaction_domain_and_adjacent_chunks() {
        let writes = [
            CoalescibleWrite {
                request_id: 1,
                transaction_id: 7,
                security_domain: 3,
                lba: 100,
                payload: vec![1; 4096],
                barrier_before: false,
                barrier_after: false,
            },
            CoalescibleWrite {
                request_id: 2,
                transaction_id: 7,
                security_domain: 3,
                lba: 108,
                payload: vec![2; 4096],
                barrier_before: false,
                barrier_after: false,
            },
            CoalescibleWrite {
                request_id: 3,
                transaction_id: 8,
                security_domain: 3,
                lba: 116,
                payload: vec![3; 4096],
                barrier_before: false,
                barrier_after: false,
            },
        ];
        let result = WriteCoalescer.coalesce(&writes).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].payload.len(), 8192);
    }
}
