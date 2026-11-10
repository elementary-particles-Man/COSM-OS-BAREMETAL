//! TUFF-SSDGd: bounded, authority-free storage delivery helpers.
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
}
