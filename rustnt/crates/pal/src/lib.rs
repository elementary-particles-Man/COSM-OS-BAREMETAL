#![no_std]
extern crate alloc;

pub mod cosm_adapter;
pub use cosm_adapter::*;

use alloc::collections::btree_map::BTreeMap;
use alloc::collections::btree_set::BTreeSet;
use alloc::vec::Vec;

use rustnt_abi::{
    NtStatus, STATUS_ACCESS_VIOLATION, STATUS_CANCELLED, STATUS_INVALID_PARAMETER, STATUS_RETRY,
};

pub const USER_ADDR_MAX: u64 = 0x0000_7FFF_FFFF_FFFF;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestKey {
    pub boot_epoch: u64,
    pub domain_epoch: u64,
    pub seq: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceRef {
    pub slot: u64,
    pub generation: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SubjectRef {
    pub task: ResourceRef,
    pub exec_epoch: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserRange {
    pub addr: u64,
    pub len: u64,
}

impl UserRange {
    pub fn validate(&self, max_len: u64) -> Result<(), NtStatus> {
        if self.len > max_len {
            return Err(STATUS_ACCESS_VIOLATION);
        }
        let end = self
            .addr
            .checked_add(self.len)
            .ok_or(STATUS_ACCESS_VIOLATION)?;
        if self.len > 0 {
            if self.addr == 0 {
                return Err(STATUS_ACCESS_VIOLATION);
            }
            if self.addr > USER_ADDR_MAX {
                return Err(STATUS_ACCESS_VIOLATION);
            }
            if end > USER_ADDR_MAX + 1 {
                return Err(STATUS_ACCESS_VIOLATION);
            }
        }
        Ok(())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Completion {
    pub key: RequestKey,
    pub status: NtStatus,
    pub information: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VmProtection {
    None,
    ReadOnly,
    ReadWrite,
    ExecuteRead,
    ExecuteReadWrite,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectOpenMode {
    Read,
    Write,
    ReadWrite,
    Execute,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectCheckResult {
    Allowed,
    Denied,
    Invisible,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuditEventKind {
    DomainStart,
    DomainStop,
    RevokeBarrier,
    AccessDenied,
    SyscallError,
    StoreCommit,
    PanicRecovery,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AuditRecord {
    pub key: RequestKey,
    pub kind: AuditEventKind,
    pub status: NtStatus,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WakeRecord {
    pub task: ResourceRef,
    pub wait_seq: u64,
    pub status: NtStatus,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreCommitResult {
    pub new_generation: u64,
    pub committed: bool,
}

pub trait Pal {
    fn domain_create(&mut self, quota_pages: u64) -> Result<ResourceRef, NtStatus>;
    fn domain_destroy(&mut self, domain: ResourceRef) -> Result<(), NtStatus>;
    fn task_create(&mut self, domain: ResourceRef) -> Result<ResourceRef, NtStatus>;
    fn vm_reserve(&mut self, domain: ResourceRef, range: UserRange) -> Result<(), NtStatus>;
    fn vm_map(
        &mut self,
        domain: ResourceRef,
        range: UserRange,
        prot: VmProtection,
    ) -> Result<(), NtStatus>;
    fn vm_protect(
        &mut self,
        domain: ResourceRef,
        range: UserRange,
        prot: VmProtection,
    ) -> Result<(), NtStatus>;
    fn vm_unmap(&mut self, domain: ResourceRef, range: UserRange) -> Result<(), NtStatus>;
    fn wait_arm(
        &mut self,
        task: ResourceRef,
        wait_seq: u64,
        deadline_ns: Option<u64>,
    ) -> Result<(), NtStatus>;
    fn wait_wake(
        &mut self,
        task: ResourceRef,
        wait_seq: u64,
        status: NtStatus,
    ) -> Result<bool, NtStatus>;
    fn object_open(
        &mut self,
        namespace_hash: u64,
        subject: SubjectRef,
        mode: ObjectOpenMode,
    ) -> Result<ResourceRef, ObjectCheckResult>;
    fn object_check(
        &self,
        namespace_hash: u64,
        subject: SubjectRef,
        mode: ObjectOpenMode,
    ) -> ObjectCheckResult;
    fn io_submit(
        &mut self,
        key: RequestKey,
        target: ResourceRef,
        offset: u64,
        len: u64,
        is_write: bool,
    ) -> Result<(), NtStatus>;
    fn io_cancel(&mut self, key: RequestKey) -> Result<bool, NtStatus>;
    fn io_query(&self, key: RequestKey) -> Option<Completion>;
    fn store_commit(
        &mut self,
        key: RequestKey,
        data_id: u64,
        expected_gen: u64,
    ) -> Result<StoreCommitResult, NtStatus>;
    fn revoke_barrier(&mut self, authority_epoch: u64) -> Result<(), NtStatus>;
    fn audit_emit(
        &mut self,
        key: RequestKey,
        kind: AuditEventKind,
        status: NtStatus,
    ) -> Result<u64, NtStatus>;
    fn current_authority_epoch(&self) -> u64;
}

pub struct MockPal {
    next_slot: u64,
    domains: BTreeSet<ResourceRef>,
    tasks: BTreeSet<ResourceRef>,
    vm_ranges: BTreeSet<(ResourceRef, UserRange)>,
    armed_waits: BTreeSet<(ResourceRef, u64)>,
    pending_wakes: BTreeMap<(ResourceRef, u64), NtStatus>,
    wake_records: Vec<WakeRecord>,
    io_inflight: BTreeSet<RequestKey>,
    io_completed: BTreeMap<RequestKey, Completion>,
    store_generations: BTreeMap<u64, u64>,
    store_keys: BTreeSet<RequestKey>,
    denied_namespaces: BTreeSet<u64>,
    invisible_namespaces: BTreeSet<u64>,
    audit_log: Vec<AuditRecord>,
    authority_epoch: u64,
    revoke_hook_error: Option<NtStatus>,
}

impl MockPal {
    pub fn new() -> Self {
        Self {
            next_slot: 1,
            domains: BTreeSet::new(),
            tasks: BTreeSet::new(),
            vm_ranges: BTreeSet::new(),
            armed_waits: BTreeSet::new(),
            pending_wakes: BTreeMap::new(),
            wake_records: Vec::new(),
            io_inflight: BTreeSet::new(),
            io_completed: BTreeMap::new(),
            store_generations: BTreeMap::new(),
            store_keys: BTreeSet::new(),
            denied_namespaces: BTreeSet::new(),
            invisible_namespaces: BTreeSet::new(),
            audit_log: Vec::new(),
            authority_epoch: 0,
            revoke_hook_error: None,
        }
    }

    fn alloc(&mut self) -> ResourceRef {
        let r = ResourceRef {
            slot: self.next_slot,
            generation: 1,
        };
        self.next_slot += 1;
        r
    }

    pub fn deny_namespace(&mut self, hash: u64) {
        self.denied_namespaces.insert(hash);
    }

    pub fn hide_namespace(&mut self, hash: u64) {
        self.invisible_namespaces.insert(hash);
    }

    pub fn complete_io(&mut self, key: RequestKey, status: NtStatus, information: u64) -> bool {
        if self.io_inflight.remove(&key) {
            self.io_completed.insert(
                key,
                Completion {
                    key,
                    status,
                    information,
                },
            );
            true
        } else {
            false
        }
    }

    pub fn set_revoke_error(&mut self, err: Option<NtStatus>) {
        self.revoke_hook_error = err;
    }

    pub fn take_audit_log(&mut self) -> Vec<AuditRecord> {
        core::mem::take(&mut self.audit_log)
    }

    pub fn is_wait_pending_wake(&self, task: ResourceRef, wait_seq: u64) -> Option<NtStatus> {
        self.pending_wakes.get(&(task, wait_seq)).copied()
    }
}

impl Default for MockPal {
    fn default() -> Self {
        Self::new()
    }
}

impl Pal for MockPal {
    fn domain_create(&mut self, _quota_pages: u64) -> Result<ResourceRef, NtStatus> {
        let r = self.alloc();
        self.domains.insert(r);
        Ok(r)
    }

    fn domain_destroy(&mut self, domain: ResourceRef) -> Result<(), NtStatus> {
        if self.domains.remove(&domain) {
            Ok(())
        } else {
            Err(STATUS_INVALID_PARAMETER)
        }
    }

    fn task_create(&mut self, domain: ResourceRef) -> Result<ResourceRef, NtStatus> {
        if !self.domains.contains(&domain) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let r = self.alloc();
        self.tasks.insert(r);
        Ok(r)
    }

    fn vm_reserve(&mut self, domain: ResourceRef, range: UserRange) -> Result<(), NtStatus> {
        range.validate(u64::MAX)?;
        if range.len == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        self.vm_ranges.insert((domain, range));
        Ok(())
    }

    fn vm_map(
        &mut self,
        domain: ResourceRef,
        range: UserRange,
        _prot: VmProtection,
    ) -> Result<(), NtStatus> {
        range.validate(u64::MAX)?;
        if range.len == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        self.vm_ranges.insert((domain, range));
        Ok(())
    }

    fn vm_protect(
        &mut self,
        domain: ResourceRef,
        range: UserRange,
        _prot: VmProtection,
    ) -> Result<(), NtStatus> {
        range.validate(u64::MAX)?;
        if !self.vm_ranges.contains(&(domain, range)) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        Ok(())
    }

    fn vm_unmap(&mut self, domain: ResourceRef, range: UserRange) -> Result<(), NtStatus> {
        if self.vm_ranges.remove(&(domain, range)) {
            Ok(())
        } else {
            Err(STATUS_INVALID_PARAMETER)
        }
    }

    fn wait_arm(
        &mut self,
        task: ResourceRef,
        wait_seq: u64,
        _deadline_ns: Option<u64>,
    ) -> Result<(), NtStatus> {
        if !self.pending_wakes.contains_key(&(task, wait_seq)) {
            self.armed_waits.insert((task, wait_seq));
        }
        Ok(())
    }

    fn wait_wake(
        &mut self,
        task: ResourceRef,
        wait_seq: u64,
        status: NtStatus,
    ) -> Result<bool, NtStatus> {
        let was_armed = self.armed_waits.remove(&(task, wait_seq));
        self.pending_wakes.insert((task, wait_seq), status);
        self.wake_records.push(WakeRecord {
            task,
            wait_seq,
            status,
        });
        Ok(was_armed)
    }

    fn object_open(
        &mut self,
        namespace_hash: u64,
        _subject: SubjectRef,
        _mode: ObjectOpenMode,
    ) -> Result<ResourceRef, ObjectCheckResult> {
        match self.object_check(namespace_hash, _subject, _mode) {
            ObjectCheckResult::Allowed => Ok(self.alloc()),
            r => Err(r),
        }
    }

    fn object_check(
        &self,
        namespace_hash: u64,
        _subject: SubjectRef,
        _mode: ObjectOpenMode,
    ) -> ObjectCheckResult {
        if self.invisible_namespaces.contains(&namespace_hash) {
            ObjectCheckResult::Invisible
        } else if self.denied_namespaces.contains(&namespace_hash) {
            ObjectCheckResult::Denied
        } else {
            ObjectCheckResult::Allowed
        }
    }

    fn io_submit(
        &mut self,
        key: RequestKey,
        _target: ResourceRef,
        _offset: u64,
        _len: u64,
        _is_write: bool,
    ) -> Result<(), NtStatus> {
        if self.io_inflight.contains(&key) || self.io_completed.contains_key(&key) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        self.io_inflight.insert(key);
        Ok(())
    }

    fn io_cancel(&mut self, key: RequestKey) -> Result<bool, NtStatus> {
        if self.io_completed.contains_key(&key) {
            return Ok(false);
        }
        if self.io_inflight.remove(&key) {
            self.io_completed.insert(
                key,
                Completion {
                    key,
                    status: STATUS_CANCELLED,
                    information: 0,
                },
            );
            Ok(true)
        } else {
            Err(STATUS_INVALID_PARAMETER)
        }
    }

    fn io_query(&self, key: RequestKey) -> Option<Completion> {
        self.io_completed.get(&key).copied()
    }

    fn store_commit(
        &mut self,
        key: RequestKey,
        data_id: u64,
        expected_gen: u64,
    ) -> Result<StoreCommitResult, NtStatus> {
        if self.store_keys.contains(&key) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let current = self.store_generations.get(&data_id).copied().unwrap_or(0);
        if current != expected_gen {
            return Err(STATUS_RETRY);
        }
        let new_generation = current + 1;
        self.store_generations.insert(data_id, new_generation);
        self.store_keys.insert(key);
        Ok(StoreCommitResult {
            new_generation,
            committed: true,
        })
    }

    fn revoke_barrier(&mut self, authority_epoch: u64) -> Result<(), NtStatus> {
        if let Some(e) = self.revoke_hook_error {
            return Err(e);
        }
        self.authority_epoch = self.authority_epoch.max(authority_epoch);
        Ok(())
    }

    fn audit_emit(
        &mut self,
        key: RequestKey,
        kind: AuditEventKind,
        status: NtStatus,
    ) -> Result<u64, NtStatus> {
        let idx = self.audit_log.len() as u64;
        self.audit_log.push(AuditRecord { key, kind, status });
        Ok(idx)
    }

    fn current_authority_epoch(&self) -> u64 {
        self.authority_epoch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_abi::STATUS_SUCCESS;

    fn key(seq: u64) -> RequestKey {
        RequestKey {
            boot_epoch: 1,
            domain_epoch: 1,
            seq,
        }
    }

    #[test]
    fn user_range_validate_ok() {
        let r = UserRange {
            addr: 0x1000,
            len: 0x1000,
        };
        assert_eq!(r.validate(0x2000), Ok(()));
        assert_eq!(UserRange { addr: 0, len: 0 }.validate(0), Ok(()));
    }

    #[test]
    fn user_range_validate_fail() {
        assert_eq!(
            UserRange {
                addr: 0x1000,
                len: 0x2001
            }
            .validate(0x2000),
            Err(STATUS_ACCESS_VIOLATION)
        );
        assert_eq!(
            UserRange { addr: 0, len: 1 }.validate(10),
            Err(STATUS_ACCESS_VIOLATION)
        );
        assert_eq!(
            UserRange {
                addr: USER_ADDR_MAX + 1,
                len: 1
            }
            .validate(10),
            Err(STATUS_ACCESS_VIOLATION)
        );
        assert_eq!(
            UserRange {
                addr: USER_ADDR_MAX,
                len: 2
            }
            .validate(10),
            Err(STATUS_ACCESS_VIOLATION)
        );
        assert_eq!(
            UserRange {
                addr: u64::MAX - 1,
                len: 2
            }
            .validate(10),
            Err(STATUS_ACCESS_VIOLATION)
        );
    }

    #[test]
    fn duplicate_request_key_io() {
        let mut pal = MockPal::new();
        let d = pal.domain_create(1).unwrap();
        assert_eq!(pal.io_submit(key(1), d, 0, 1, false), Ok(()));
        assert_eq!(
            pal.io_submit(key(1), d, 0, 1, false),
            Err(STATUS_INVALID_PARAMETER)
        );
        assert!(pal.complete_io(key(1), STATUS_SUCCESS, 0));
        assert_eq!(
            pal.io_submit(key(1), d, 0, 1, false),
            Err(STATUS_INVALID_PARAMETER)
        );
    }

    #[test]
    fn wake_before_park() {
        let mut pal = MockPal::new();
        let d = pal.domain_create(1).unwrap();
        let t = pal.task_create(d).unwrap();
        assert_eq!(pal.wait_wake(t, 7, STATUS_SUCCESS), Ok(false));
        assert_eq!(pal.is_wait_pending_wake(t, 7), Some(STATUS_SUCCESS));
        assert_eq!(pal.wait_arm(t, 7, None), Ok(()));
        assert_eq!(pal.wait_wake(t, 7, STATUS_SUCCESS), Ok(false));
        // Normal park then wake
        assert_eq!(pal.wait_arm(t, 8, None), Ok(()));
        assert_eq!(pal.wait_wake(t, 8, STATUS_SUCCESS), Ok(true));
    }

    #[test]
    fn revoke_barrier_success_and_failure() {
        let mut pal = MockPal::new();
        assert_eq!(pal.revoke_barrier(5), Ok(()));
        assert_eq!(pal.current_authority_epoch(), 5);
        assert_eq!(pal.revoke_barrier(3), Ok(()));
        assert_eq!(pal.current_authority_epoch(), 5);
        pal.set_revoke_error(Some(STATUS_ACCESS_VIOLATION));
        assert_eq!(pal.revoke_barrier(9), Err(STATUS_ACCESS_VIOLATION));
        assert_eq!(pal.current_authority_epoch(), 5);
        pal.set_revoke_error(None);
        assert_eq!(pal.revoke_barrier(9), Ok(()));
        assert_eq!(pal.current_authority_epoch(), 9);
    }

    #[test]
    fn store_commit_conflict() {
        let mut pal = MockPal::new();
        assert_eq!(pal.store_commit(key(1), 42, 0).unwrap().new_generation, 1);
        assert_eq!(pal.store_commit(key(2), 42, 0), Err(STATUS_RETRY));
        assert_eq!(pal.store_commit(key(2), 42, 1).unwrap().new_generation, 2);
        assert_eq!(
            pal.store_commit(key(1), 42, 2),
            Err(STATUS_INVALID_PARAMETER)
        );
    }

    #[test]
    fn io_cancel_vs_complete_uniqueness() {
        let mut pal = MockPal::new();
        let d = pal.domain_create(1).unwrap();
        pal.io_submit(key(1), d, 0, 1, false).unwrap();
        assert!(pal.complete_io(key(1), STATUS_SUCCESS, 42));
        assert!(!pal.complete_io(key(1), STATUS_SUCCESS, 0));
        assert_eq!(pal.io_cancel(key(1)), Ok(false));

        pal.io_submit(key(2), d, 0, 1, false).unwrap();
        assert_eq!(pal.io_cancel(key(2)), Ok(true));
        assert!(!pal.complete_io(key(2), STATUS_SUCCESS, 0));
        assert_eq!(pal.io_cancel(key(2)), Ok(false));
        assert_eq!(pal.io_cancel(key(99)), Err(STATUS_INVALID_PARAMETER));
        assert_eq!(pal.io_query(key(2)).unwrap().status, STATUS_CANCELLED);
    }
}
