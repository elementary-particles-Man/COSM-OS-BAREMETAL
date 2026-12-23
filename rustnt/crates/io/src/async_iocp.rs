use super::{IoCompletionPort, IoRequest, IoRequestState, IocpPacket};
use alloc::collections::BTreeMap;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::string::ToString;
use rustnt_abi::{
    Handle, NtStatus, STATUS_ACCESS_DENIED, STATUS_CANCELLED, STATUS_DELETE_PENDING,
    STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER, STATUS_OBJECT_NAME_NOT_FOUND,
    STATUS_SHARING_VIOLATION, STATUS_SUCCESS,
};
use rustnt_pal::{ObjectCheckResult, ObjectOpenMode, Pal, RequestKey, ResourceRef, SubjectRef};

pub struct OpenHandleIdentity {
    pub handle: Handle,
    pub data_id: u64,
    pub cosm_ref: ResourceRef,
    pub path: String,
    pub share_mode: u32,
    pub open_mode: ObjectOpenMode,
    pub delete_pending: bool,
    pub closed: bool,
    pub in_flight_count: u64,
    pub authority_epoch: u64,
    pub iocp_binding: Option<(u64, u64)>,
}

pub struct AsyncIoTracker {
    pub handles: BTreeMap<Handle, OpenHandleIdentity>,
    pub paths: BTreeMap<String, u64>,
    #[allow(clippy::type_complexity)]
    pub requests: BTreeMap<RequestKey, (IoRequest, Option<(u64, u64)>, u64)>,
    pub iocps: BTreeMap<u64, IoCompletionPort>,
    pub active_domain_epoch: u64,
    pub current_authority_epoch: u64,
    pub next_iocp_id: u64,
}

impl AsyncIoTracker {
    pub fn new(active_domain_epoch: u64, authority_epoch: u64) -> Self {
        Self {
            handles: BTreeMap::new(),
            paths: BTreeMap::new(),
            requests: BTreeMap::new(),
            iocps: BTreeMap::new(),
            active_domain_epoch,
            current_authority_epoch: authority_epoch,
            next_iocp_id: 1,
        }
    }

    pub fn create_iocp(&mut self, max_concurrency: u32) -> u64 {
        let id = self.next_iocp_id;
        self.next_iocp_id += 1;
        let port = IoCompletionPort {
            queue: VecDeque::new(),
            max_concurrency,
            ..Default::default()
        };
        self.iocps.insert(id, port);
        id
    }

    pub fn bind_iocp(
        &mut self,
        handle: Handle,
        iocp_id: u64,
        completion_key: u64,
    ) -> Result<(), NtStatus> {
        if !self.iocps.contains_key(&iocp_id) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let h = self.handles.get_mut(&handle).ok_or(STATUS_INVALID_HANDLE)?;
        if h.closed {
            return Err(STATUS_INVALID_HANDLE);
        }
        h.iocp_binding = Some((iocp_id, completion_key));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_named(
        &mut self,
        pal: &mut dyn Pal,
        path: &str,
        data_id: u64,
        ns_hash: u64,
        subject: SubjectRef,
        handle: Handle,
        mode: ObjectOpenMode,
        share_mode: u32,
    ) -> Result<u64, NtStatus> {
        let cosm_ref = match pal.object_open(ns_hash, subject, mode) {
            Ok(r) => r,
            Err(ObjectCheckResult::Invisible) => return Err(STATUS_OBJECT_NAME_NOT_FOUND),
            Err(ObjectCheckResult::Denied) => return Err(STATUS_ACCESS_DENIED),
            Err(_) => return Err(STATUS_ACCESS_DENIED),
        };
        if let Some(existing) = self.handles.get(&handle) {
            if !existing.closed {
                return Err(STATUS_INVALID_PARAMETER);
            }
        }
        for h in self.handles.values() {
            if h.data_id == data_id && !h.closed && h.delete_pending {
                return Err(STATUS_DELETE_PENDING);
            }
        }
        for h in self.handles.values() {
            if h.data_id == data_id && !h.closed && (h.share_mode == 1 || share_mode == 1) {
                return Err(STATUS_SHARING_VIOLATION);
            }
        }
        self.paths.entry(path.to_string()).or_insert(data_id);
        let identity = OpenHandleIdentity {
            handle,
            data_id,
            cosm_ref,
            path: path.to_string(),
            share_mode,
            open_mode: mode,
            delete_pending: false,
            closed: false,
            in_flight_count: 0,
            authority_epoch: self.current_authority_epoch,
            iocp_binding: None,
        };
        self.handles.insert(handle, identity);
        Ok(data_id)
    }

    pub fn rename_path(&mut self, old_path: &str, new_path: &str) -> Result<u64, NtStatus> {
        let data_id = self
            .paths
            .remove(old_path)
            .ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        self.paths.insert(new_path.to_string(), data_id);
        Ok(data_id)
    }

    pub fn mark_delete_pending(&mut self, handle: Handle) -> Result<(), NtStatus> {
        let h = self.handles.get_mut(&handle).ok_or(STATUS_INVALID_HANDLE)?;
        h.delete_pending = true;
        Ok(())
    }

    pub fn close_handle(&mut self, handle: Handle) -> Result<bool, NtStatus> {
        let h = self.handles.get_mut(&handle).ok_or(STATUS_INVALID_HANDLE)?;
        h.closed = true;
        if h.in_flight_count == 0 {
            self.handles.remove(&handle);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn submit(
        &mut self,
        pal: &mut dyn Pal,
        key: RequestKey,
        handle: Handle,
        offset: u64,
        len: u64,
        is_write: bool,
    ) -> Result<(), NtStatus> {
        if key.domain_epoch != self.active_domain_epoch {
            return Err(STATUS_ACCESS_DENIED);
        }
        if self.requests.contains_key(&key) {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let h = self.handles.get(&handle).ok_or(STATUS_INVALID_HANDLE)?;
        if h.closed {
            return Err(STATUS_INVALID_HANDLE);
        }
        if h.authority_epoch < self.current_authority_epoch {
            return Err(STATUS_ACCESS_DENIED);
        }
        let binding = h.iocp_binding;
        let epoch = h.authority_epoch;
        let cosm_ref = h.cosm_ref;
        pal.io_submit(key, cosm_ref, offset, len, is_write)?;
        if let Some(h) = self.handles.get_mut(&handle) {
            h.in_flight_count += 1;
        }
        let req = IoRequest {
            key,
            file_handle: handle,
            offset,
            len,
            is_write,
            state: IoRequestState::Submitted,
            cancel_requested: false,
            final_status: Some(STATUS_SUCCESS),
            information: 0,
        };
        self.requests.insert(key, (req, binding, epoch));
        Ok(())
    }

    fn finish_request(
        &mut self,
        key: &RequestKey,
        state: IoRequestState,
        status: NtStatus,
        information: u64,
    ) -> bool {
        let entry = match self.requests.get_mut(key) {
            Some(e) => e,
            None => return false,
        };
        if matches!(
            entry.0.state,
            IoRequestState::Completed | IoRequestState::Cancelled
        ) {
            return false;
        }
        entry.0.state = state;
        entry.0.final_status = Some(status);
        entry.0.information = information;
        let binding = entry.1;
        let handle = entry.0.file_handle;
        if let Some(h) = self.handles.get_mut(&handle) {
            if h.in_flight_count > 0 {
                h.in_flight_count -= 1;
            }
            if h.closed && h.in_flight_count == 0 {
                self.handles.remove(&handle);
            }
        }
        if let Some((iocp_id, completion_key)) = binding {
            if let Some(port) = self.iocps.get_mut(&iocp_id) {
                let packet = IocpPacket {
                    key: completion_key,
                    status,
                    information,
                    overlapped: 0,
                };
                port.queue.push_back(packet);
            }
        }
        true
    }

    pub fn request_cancel(&mut self, pal: &mut dyn Pal, key: RequestKey) -> Result<bool, NtStatus> {
        let entry = self.requests.get_mut(&key).ok_or(STATUS_INVALID_HANDLE)?;
        if matches!(
            entry.0.state,
            IoRequestState::Completed | IoRequestState::Cancelled
        ) {
            return Ok(false);
        }
        entry.0.cancel_requested = true;
        let cancelled = pal.io_cancel(key)?;
        if cancelled {
            self.finish_request(&key, IoRequestState::Cancelled, STATUS_CANCELLED, 0);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn complete(
        &mut self,
        key: RequestKey,
        status: NtStatus,
        information: u64,
    ) -> Result<bool, NtStatus> {
        if key.domain_epoch != self.active_domain_epoch {
            return Err(STATUS_ACCESS_DENIED);
        }
        let entry = self.requests.get(&key).ok_or(STATUS_INVALID_HANDLE)?;
        if entry.2 < self.current_authority_epoch {
            return Err(STATUS_ACCESS_DENIED);
        }
        if matches!(
            entry.0.state,
            IoRequestState::Completed | IoRequestState::Cancelled
        ) {
            return Ok(false);
        }
        self.finish_request(&key, IoRequestState::Completed, status, information);
        Ok(true)
    }

    pub fn advance_revoke_epoch(&mut self, new_epoch: u64) {
        self.current_authority_epoch = new_epoch;
    }

    pub fn advance_domain_epoch(&mut self, new_epoch: u64) {
        self.active_domain_epoch = new_epoch;
    }

    pub fn pop_iocp(&mut self, iocp_id: u64) -> Result<Option<IocpPacket>, NtStatus> {
        let port = self.iocps.get_mut(&iocp_id).ok_or(STATUS_INVALID_HANDLE)?;
        Ok(port.queue.pop_front())
    }

    pub fn handle_data_id(&self, handle: Handle) -> Option<u64> {
        self.handles.get(&handle).map(|h| h.data_id)
    }

    pub fn live_handle_entries(&self) -> usize {
        self.handles.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_pal::MockPal;

    fn subject() -> SubjectRef {
        SubjectRef {
            task: ResourceRef {
                slot: 1,
                generation: 1,
            },
            exec_epoch: 1,
        }
    }
    fn key(epoch: u64, id: u64) -> RequestKey {
        RequestKey {
            boot_epoch: 1,
            domain_epoch: epoch,
            seq: id,
        }
    }

    #[test]
    fn rename_preserves_open_handle_data_id() {
        let mut pal = MockPal::new();
        let mut t = AsyncIoTracker::new(1, 1);
        t.open_named(
            &mut pal,
            "/a",
            42,
            1,
            subject(),
            100,
            ObjectOpenMode::Read,
            0,
        )
        .unwrap();
        assert_eq!(t.rename_path("/a", "/b").unwrap(), 42);
        assert_eq!(t.handle_data_id(100), Some(42));
        assert_eq!(t.paths.get("/b"), Some(&42));
        assert!(!t.paths.contains_key("/a"));
    }

    #[test]
    fn close_separated_from_inflight_io_lifetime() {
        let mut pal = MockPal::new();
        let mut t = AsyncIoTracker::new(1, 1);
        t.open_named(
            &mut pal,
            "/a",
            42,
            1,
            subject(),
            100,
            ObjectOpenMode::Read,
            0,
        )
        .unwrap();
        t.submit(&mut pal, key(1, 1), 100, 0, 10, false).unwrap();
        assert!(!t.close_handle(100).unwrap());
        assert_eq!(t.live_handle_entries(), 1);
        assert!(t.complete(key(1, 1), STATUS_SUCCESS, 10).unwrap());
        assert_eq!(t.live_handle_entries(), 0);
    }

    #[test]
    fn iocp_posted_once_no_duplicate_on_cancel_vs_complete() {
        let mut pal = MockPal::new();
        let mut t = AsyncIoTracker::new(1, 1);
        let iocp = t.create_iocp(1);
        t.open_named(
            &mut pal,
            "/a",
            42,
            1,
            subject(),
            100,
            ObjectOpenMode::Read,
            0,
        )
        .unwrap();
        t.bind_iocp(100, iocp, 777).unwrap();
        t.submit(&mut pal, key(1, 1), 100, 0, 10, false).unwrap();
        assert!(t.request_cancel(&mut pal, key(1, 1)).unwrap());
        assert!(!t.complete(key(1, 1), STATUS_SUCCESS, 0).unwrap());
        assert!(!t.request_cancel(&mut pal, key(1, 1)).unwrap());
        let pkt = t.pop_iocp(iocp).unwrap().unwrap();
        assert_eq!(pkt.key, 777);
        assert_eq!(pkt.status, STATUS_CANCELLED);
        assert!(t.pop_iocp(iocp).unwrap().is_none());
    }

    #[test]
    fn late_completion_rejected_after_domain_epoch_or_revoke() {
        let mut pal = MockPal::new();
        let mut t = AsyncIoTracker::new(1, 1);
        t.open_named(
            &mut pal,
            "/a",
            42,
            1,
            subject(),
            100,
            ObjectOpenMode::Read,
            0,
        )
        .unwrap();
        t.submit(&mut pal, key(1, 1), 100, 0, 10, false).unwrap();
        t.advance_domain_epoch(2);
        assert_eq!(
            t.complete(key(1, 1), STATUS_SUCCESS, 0),
            Err(STATUS_ACCESS_DENIED)
        );
        t.advance_domain_epoch(1);
        t.advance_revoke_epoch(2);
        assert_eq!(
            t.complete(key(1, 1), STATUS_SUCCESS, 0),
            Err(STATUS_ACCESS_DENIED)
        );
    }

    #[test]
    fn cancel_request_when_pal_not_stopped_leaves_submitted() {
        let mut pal = MockPal::new();
        let mut t = AsyncIoTracker::new(1, 1);
        t.open_named(
            &mut pal,
            "/a",
            42,
            1,
            subject(),
            100,
            ObjectOpenMode::Read,
            0,
        )
        .unwrap();
        t.submit(&mut pal, key(1, 1), 100, 0, 10, false).unwrap();
        assert!(pal.complete_io(key(1, 1), STATUS_SUCCESS, 1));
        assert!(!t.request_cancel(&mut pal, key(1, 1)).unwrap());
        let (req, _, _) = t.requests.get(&key(1, 1)).unwrap();
        assert!(matches!(req.state, IoRequestState::Submitted));
        assert!(req.cancel_requested);
        assert!(t.complete(key(1, 1), STATUS_SUCCESS, 10).unwrap());
    }

    #[test]
    fn delete_pending_and_share_conflict() {
        let mut pal = MockPal::new();
        let mut t = AsyncIoTracker::new(1, 1);
        t.open_named(
            &mut pal,
            "/a",
            42,
            1,
            subject(),
            100,
            ObjectOpenMode::Read,
            0,
        )
        .unwrap();
        t.mark_delete_pending(100).unwrap();
        assert_eq!(
            t.open_named(
                &mut pal,
                "/b",
                42,
                1,
                subject(),
                101,
                ObjectOpenMode::Read,
                0
            ),
            Err(STATUS_DELETE_PENDING)
        );
        let mut t2 = AsyncIoTracker::new(1, 1);
        t2.open_named(
            &mut pal,
            "/a",
            42,
            1,
            subject(),
            100,
            ObjectOpenMode::Read,
            1,
        )
        .unwrap();
        assert_eq!(
            t2.open_named(
                &mut pal,
                "/b",
                42,
                1,
                subject(),
                101,
                ObjectOpenMode::Read,
                0
            ),
            Err(STATUS_SHARING_VIOLATION)
        );
    }
}
