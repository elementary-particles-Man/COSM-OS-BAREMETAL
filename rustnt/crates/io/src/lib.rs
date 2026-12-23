#![no_std]
extern crate alloc;

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

use rustnt_abi::{Handle, NtStatus};
use rustnt_pal::{ObjectCheckResult, ObjectOpenMode, Pal, RequestKey, ResourceRef, SubjectRef};

pub const FILE_SHARE_READ: u32 = 1;
pub const FILE_SHARE_WRITE: u32 = 2;
pub const FILE_SHARE_DELETE: u32 = 4;

pub mod async_iocp;
pub use async_iocp::*;

pub const STATUS_OBJECT_NAME_NOT_FOUND: NtStatus = 0xC000000Eu32 as i32;
pub const STATUS_ACCESS_DENIED: NtStatus = 0xC0000022u32 as i32;
pub const STATUS_DELETE_PENDING: NtStatus = 0xC00000DCu32 as i32;
pub const STATUS_SHARING_VIOLATION: NtStatus = 0xC0000041u32 as i32;
pub const STATUS_CANCELLED: NtStatus = 0xC0000120u32 as i32;
pub const STATUS_INVALID_HANDLE: NtStatus = 0xC0000008u32 as i32;
pub const STATUS_INVALID_PARAMETER: NtStatus = 0xC000000Du32 as i32;
pub const STATUS_SUCCESS: NtStatus = 0x00000000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileObject {
    pub data_id: u64,
    pub cosm_ref: ResourceRef,
    pub open_mode: ObjectOpenMode,
    pub share_mode: u32,
    pub offset: u64,
    pub delete_pending: bool,
    pub authority_epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteRangeLock {
    pub owner_handle: Handle,
    pub offset: u64,
    pub len: u64,
    pub exclusive: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum IoRequestState {
    Captured,
    Submitted,
    Completing,
    Completed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoRequest {
    pub key: RequestKey,
    pub file_handle: Handle,
    pub offset: u64,
    pub len: u64,
    pub is_write: bool,
    pub state: IoRequestState,
    pub cancel_requested: bool,
    pub final_status: Option<NtStatus>,
    pub information: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IocpPacket {
    pub key: u64,
    pub status: NtStatus,
    pub information: u64,
    pub overlapped: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct IoCompletionPort {
    pub max_concurrency: u32,
    pub active_threads: u32,
    pub queue: VecDeque<IocpPacket>,
}

impl IoCompletionPort {
    pub fn new(max_concurrency: u32) -> Self {
        Self {
            max_concurrency,
            active_threads: 0,
            queue: VecDeque::new(),
        }
    }
    pub fn post(&mut self, packet: IocpPacket) {
        self.queue.push_back(packet);
    }
    pub fn pop(&mut self) -> Option<IocpPacket> {
        self.queue.pop_front()
    }
}

pub struct IoManager {
    files: BTreeMap<Handle, FileObject>,
    requests: BTreeMap<RequestKey, IoRequest>,
    locks: Vec<ByteRangeLock>,
    iocps: BTreeMap<u64, IoCompletionPort>,
    next_iocp_id: u64,
}

impl Default for IoManager {
    fn default() -> Self {
        Self::new()
    }
}

impl IoManager {
    pub fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            requests: BTreeMap::new(),
            locks: Vec::new(),
            iocps: BTreeMap::new(),
            next_iocp_id: 1,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_file(
        &mut self,
        pal: &mut dyn Pal,
        data_id: u64,
        namespace_hash: u64,
        subject: SubjectRef,
        handle: Handle,
        mode: ObjectOpenMode,
        share_mode: u32,
    ) -> Result<u64, NtStatus> {
        let result = pal.object_open(namespace_hash, subject, mode);
        let cosm_ref = match result {
            Ok(ResourceRef { slot, generation }) => ResourceRef { slot, generation },
            Err(ObjectCheckResult::Invisible) => {
                return Err(STATUS_OBJECT_NAME_NOT_FOUND);
            }
            Err(ObjectCheckResult::Denied) => return Err(STATUS_ACCESS_DENIED),
            Err(ObjectCheckResult::Allowed) => {
                return Err(STATUS_INVALID_PARAMETER);
            }
        };
        let _ = data_id;
        for fo in self.files.values() {
            if fo.data_id == data_id && fo.delete_pending {
                return Err(STATUS_DELETE_PENDING);
            }
        }
        for fo in self.files.values() {
            if fo.data_id == data_id {
                if fo.share_mode == 0 || share_mode == 0 {
                    return Err(STATUS_SHARING_VIOLATION);
                }
                if (fo.share_mode & share_mode) == 0 {
                    return Err(STATUS_SHARING_VIOLATION);
                }
            }
        }
        let fo = FileObject {
            data_id,
            cosm_ref,
            open_mode: mode,
            share_mode,
            offset: 0,
            delete_pending: false,
            authority_epoch: 0,
        };
        self.files.insert(handle, fo);
        Ok(data_id)
    }

    pub fn close_file(&mut self, handle: Handle) {
        self.files.remove(&handle);
        self.locks.retain(|l| l.owner_handle != handle);
    }

    pub fn mark_delete_pending(&mut self, handle: Handle) -> Result<(), NtStatus> {
        match self.files.get_mut(&handle) {
            Some(fo) => {
                fo.delete_pending = true;
                Ok(())
            }
            None => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn lock_range(
        &mut self,
        handle: Handle,
        offset: u64,
        len: u64,
        exclusive: bool,
    ) -> Result<(), NtStatus> {
        if !self.files.contains_key(&handle) {
            return Err(STATUS_INVALID_HANDLE);
        }
        if len == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let end = offset.saturating_add(len);
        for l in &self.locks {
            if l.owner_handle == handle {
                continue;
            }
            let l_end = l.offset.saturating_add(l.len);
            let overlap = offset < l_end && l.offset < end;
            if overlap && (exclusive || l.exclusive) {
                return Err(STATUS_SHARING_VIOLATION);
            }
        }
        self.locks.push(ByteRangeLock {
            owner_handle: handle,
            offset,
            len,
            exclusive,
        });
        Ok(())
    }

    pub fn submit_io(
        &mut self,
        pal: &mut dyn Pal,
        key: RequestKey,
        handle: Handle,
        offset: u64,
        len: u64,
        is_write: bool,
    ) -> Result<(), NtStatus> {
        let target = match self.files.get(&handle) {
            Some(fo) => fo.cosm_ref,
            None => return Err(STATUS_INVALID_HANDLE),
        };
        pal.io_submit(key, target, offset, len, is_write)?;
        self.requests.insert(
            key,
            IoRequest {
                key,
                file_handle: handle,
                offset,
                len,
                is_write,
                state: IoRequestState::Submitted,
                cancel_requested: false,
                final_status: None,
                information: 0,
            },
        );
        Ok(())
    }

    pub fn request_cancel(&mut self, pal: &mut dyn Pal, key: RequestKey) -> Result<bool, NtStatus> {
        let req = self
            .requests
            .get_mut(&key)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        if req.state == IoRequestState::Completed || req.state == IoRequestState::Cancelled {
            return Ok(false);
        }
        req.cancel_requested = true;
        let cancelled = pal.io_cancel(key)?;
        if cancelled
            && req.state != IoRequestState::Completed
            && req.state != IoRequestState::Cancelled
        {
            req.state = IoRequestState::Cancelled;
            req.final_status = Some(STATUS_CANCELLED);
        }
        Ok(cancelled)
    }

    pub fn complete_io(
        &mut self,
        key: RequestKey,
        status: NtStatus,
        information: u64,
    ) -> Result<bool, NtStatus> {
        let req = self
            .requests
            .get_mut(&key)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        match req.state {
            IoRequestState::Submitted | IoRequestState::Completing => {
                req.state = IoRequestState::Completed;
                req.final_status = Some(status);
                req.information = information;
                Ok(true)
            }
            IoRequestState::Completed | IoRequestState::Cancelled => Ok(false),
            IoRequestState::Captured => {
                req.state = IoRequestState::Completed;
                req.final_status = Some(status);
                req.information = information;
                Ok(true)
            }
        }
    }

    pub fn get_request(&self, key: RequestKey) -> Option<&IoRequest> {
        self.requests.get(&key)
    }

    pub fn create_iocp(&mut self, max_concurrency: u32) -> u64 {
        let id = self.next_iocp_id;
        self.next_iocp_id += 1;
        self.iocps
            .insert(id, IoCompletionPort::new(max_concurrency));
        id
    }

    pub fn post_iocp(&mut self, iocp_id: u64, packet: IocpPacket) -> Result<(), NtStatus> {
        match self.iocps.get_mut(&iocp_id) {
            Some(p) => {
                p.post(packet);
                Ok(())
            }
            None => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn pop_iocp(&mut self, iocp_id: u64) -> Result<Option<IocpPacket>, NtStatus> {
        match self.iocps.get_mut(&iocp_id) {
            Some(p) => Ok(p.pop()),
            None => Err(STATUS_INVALID_HANDLE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_abi::{Handle, NtStatus};
    use rustnt_pal::{
        AuditEventKind, Completion, ObjectCheckResult, ObjectOpenMode, Pal, RequestKey,
        ResourceRef, StoreCommitResult, SubjectRef, UserRange, VmProtection,
    };

    struct MockPal {
        open_result: ObjectCheckResult,
        cancel_result: bool,
        submit_ok: bool,
    }
    impl MockPal {
        fn new() -> Self {
            Self {
                open_result: ObjectCheckResult::Allowed,
                cancel_result: true,
                submit_ok: true,
            }
        }
    }
    impl Pal for MockPal {
        fn domain_create(&mut self, _quota_pages: u64) -> Result<ResourceRef, NtStatus> {
            Ok(ResourceRef {
                slot: 1,
                generation: 1,
            })
        }
        fn domain_destroy(&mut self, _domain: ResourceRef) -> Result<(), NtStatus> {
            Ok(())
        }
        fn task_create(&mut self, _domain: ResourceRef) -> Result<ResourceRef, NtStatus> {
            Ok(ResourceRef {
                slot: 2,
                generation: 1,
            })
        }
        fn vm_reserve(&mut self, _domain: ResourceRef, _range: UserRange) -> Result<(), NtStatus> {
            Ok(())
        }
        fn vm_map(
            &mut self,
            _domain: ResourceRef,
            _range: UserRange,
            _prot: VmProtection,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn vm_protect(
            &mut self,
            _domain: ResourceRef,
            _range: UserRange,
            _prot: VmProtection,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn vm_unmap(&mut self, _domain: ResourceRef, _range: UserRange) -> Result<(), NtStatus> {
            Ok(())
        }
        fn wait_arm(
            &mut self,
            _task: ResourceRef,
            _wait_seq: u64,
            _deadline_ns: Option<u64>,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn wait_wake(
            &mut self,
            _task: ResourceRef,
            _wait_seq: u64,
            _status: NtStatus,
        ) -> Result<bool, NtStatus> {
            Ok(true)
        }
        fn object_open(
            &mut self,
            _namespace_hash: u64,
            _subject: SubjectRef,
            _mode: ObjectOpenMode,
        ) -> Result<ResourceRef, ObjectCheckResult> {
            match self.open_result {
                ObjectCheckResult::Allowed => Ok(ResourceRef {
                    slot: 1,
                    generation: 1,
                }),
                other => Err(other),
            }
        }
        fn object_check(
            &self,
            _namespace_hash: u64,
            _subject: SubjectRef,
            _mode: ObjectOpenMode,
        ) -> ObjectCheckResult {
            self.open_result
        }
        fn io_submit(
            &mut self,
            _key: RequestKey,
            _target: ResourceRef,
            _offset: u64,
            _len: u64,
            _is_write: bool,
        ) -> Result<(), NtStatus> {
            if self.submit_ok {
                Ok(())
            } else {
                Err(STATUS_ACCESS_DENIED)
            }
        }
        fn io_cancel(&mut self, _key: RequestKey) -> Result<bool, NtStatus> {
            Ok(self.cancel_result)
        }
        fn io_query(&self, _key: RequestKey) -> Option<Completion> {
            None
        }
        fn store_commit(
            &mut self,
            _key: RequestKey,
            _data_id: u64,
            _expected_gen: u64,
        ) -> Result<StoreCommitResult, NtStatus> {
            Ok(StoreCommitResult {
                new_generation: 1,
                committed: true,
            })
        }
        fn revoke_barrier(&mut self, _authority_epoch: u64) -> Result<(), NtStatus> {
            Ok(())
        }
        fn audit_emit(
            &mut self,
            _key: RequestKey,
            _kind: AuditEventKind,
            _status: NtStatus,
        ) -> Result<u64, NtStatus> {
            Ok(1)
        }
        fn current_authority_epoch(&self) -> u64 {
            0
        }
    }

    fn h(v: u64) -> Handle {
        v
    }
    fn k(v: u64) -> RequestKey {
        RequestKey {
            boot_epoch: 0,
            domain_epoch: 0,
            seq: v,
        }
    }
    fn subj() -> SubjectRef {
        SubjectRef {
            task: ResourceRef {
                slot: 1,
                generation: 1,
            },
            exec_epoch: 0,
        }
    }
    fn mode() -> ObjectOpenMode {
        ObjectOpenMode::ReadWrite
    }

    #[test]
    fn share_conflict() {
        let mut mgr = IoManager::new();
        let mut pal = MockPal::new();
        assert!(mgr
            .open_file(&mut pal, 10, 1, subj(), h(1), mode(), 0)
            .is_ok());
        assert_eq!(
            mgr.open_file(&mut pal, 10, 1, subj(), h(2), mode(), 0),
            Err(STATUS_SHARING_VIOLATION)
        );
        mgr.close_file(h(1));
        assert!(mgr
            .open_file(&mut pal, 10, 1, subj(), h(1), mode(), FILE_SHARE_READ)
            .is_ok());
        let mut mgr2 = IoManager::new();
        assert!(mgr2
            .open_file(&mut pal, 20, 1, subj(), h(1), mode(), FILE_SHARE_READ)
            .is_ok());
        assert_eq!(
            mgr2.open_file(&mut pal, 20, 1, subj(), h(2), mode(), FILE_SHARE_WRITE),
            Err(STATUS_SHARING_VIOLATION)
        );
    }

    #[test]
    fn delete_pending_blocks_new_open() {
        let mut mgr = IoManager::new();
        let mut pal = MockPal::new();
        assert!(mgr
            .open_file(&mut pal, 10, 1, subj(), h(1), mode(), FILE_SHARE_READ)
            .is_ok());
        assert!(mgr.mark_delete_pending(h(1)).is_ok());
        assert_eq!(
            mgr.open_file(&mut pal, 10, 1, subj(), h(2), mode(), FILE_SHARE_READ),
            Err(STATUS_DELETE_PENDING)
        );
    }

    #[test]
    fn cancel_vs_complete_unique_terminal() {
        let mut mgr = IoManager::new();
        let mut pal = MockPal::new();
        assert!(mgr
            .open_file(&mut pal, 10, 1, subj(), h(1), mode(), FILE_SHARE_READ)
            .is_ok());
        assert!(mgr.submit_io(&mut pal, k(1), h(1), 0, 16, false).is_ok());
        assert_eq!(mgr.request_cancel(&mut pal, k(1)), Ok(true));
        assert_eq!(
            mgr.get_request(k(1)).unwrap().state,
            IoRequestState::Cancelled
        );
        assert_eq!(mgr.complete_io(k(1), STATUS_SUCCESS, 16), Ok(false));
        assert_eq!(
            mgr.get_request(k(1)).unwrap().state,
            IoRequestState::Cancelled
        );
        assert_eq!(
            mgr.get_request(k(1)).unwrap().final_status,
            Some(STATUS_CANCELLED)
        );

        assert!(mgr.submit_io(&mut pal, k(2), h(1), 0, 16, false).is_ok());
        assert_eq!(mgr.complete_io(k(2), STATUS_SUCCESS, 16), Ok(true));
        assert_eq!(mgr.request_cancel(&mut pal, k(2)), Ok(false));
        assert_eq!(
            mgr.get_request(k(2)).unwrap().state,
            IoRequestState::Completed
        );
    }

    #[test]
    fn iocp_fifo_order() {
        let mut mgr = IoManager::new();
        let id = mgr.create_iocp(2);
        mgr.post_iocp(
            id,
            IocpPacket {
                key: 1,
                status: STATUS_SUCCESS,
                information: 1,
                overlapped: 0,
            },
        )
        .unwrap();
        mgr.post_iocp(
            id,
            IocpPacket {
                key: 2,
                status: STATUS_SUCCESS,
                information: 2,
                overlapped: 0,
            },
        )
        .unwrap();
        assert_eq!(mgr.pop_iocp(id).unwrap().unwrap().key, 1);
        assert_eq!(mgr.pop_iocp(id).unwrap().unwrap().key, 2);
        assert!(mgr.pop_iocp(id).unwrap().is_none());
    }

    #[test]
    fn byte_range_lock_overlap() {
        let mut mgr = IoManager::new();
        let mut pal = MockPal::new();
        assert!(mgr
            .open_file(&mut pal, 10, 1, subj(), h(1), mode(), FILE_SHARE_READ)
            .is_ok());
        assert!(mgr
            .open_file(&mut pal, 10, 1, subj(), h(2), mode(), FILE_SHARE_READ)
            .is_ok());
        assert!(mgr.lock_range(h(1), 0, 100, true).is_ok());
        assert_eq!(
            mgr.lock_range(h(2), 50, 100, true),
            Err(STATUS_SHARING_VIOLATION)
        );
        assert!(mgr.lock_range(h(2), 100, 100, false).is_ok());
        assert!(mgr.lock_range(h(1), 200, 10, false).is_ok());
        assert!(mgr.lock_range(h(2), 200, 10, false).is_ok());
    }
}
