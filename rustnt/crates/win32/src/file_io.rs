use alloc::collections::BTreeMap;
use rustnt_abi::{Handle, NtStatus};
use rustnt_io::{AsyncIoTracker, IocpPacket};
use rustnt_pal::{ObjectOpenMode, Pal, RequestKey, SubjectRef};

pub const FILE_SHARE_READ: u32 = 0x0000_0001;
pub const FILE_SHARE_WRITE: u32 = 0x0000_0002;
pub const FILE_SHARE_DELETE: u32 = 0x0000_0004;

pub const WIN32_SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

fn nt_to_u32(status: NtStatus) -> u32 {
    rustnt_ntdll::rtl_nt_status_to_dos_error(status)
}

pub struct Win32FileSystem {
    tracker: AsyncIoTracker,
    boot_epoch: u64,
    domain_epoch: u64,
    seq: u64,
    last_error: u32,
    file_offsets: BTreeMap<Handle, u64>,
}

impl Win32FileSystem {
    pub fn new(boot_epoch: u64, domain_epoch: u64, authority_epoch: u64) -> Self {
        Self {
            tracker: AsyncIoTracker::new(domain_epoch, authority_epoch),
            boot_epoch,
            domain_epoch,
            seq: 0,
            last_error: 0,
            file_offsets: BTreeMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_file(
        &mut self,
        pal: &mut dyn Pal,
        path: &str,
        data_id: u64,
        ns_hash: u64,
        subject: SubjectRef,
        mode: ObjectOpenMode,
        share_mode: u32,
    ) -> Option<Handle> {
        let handle = data_id;
        match self.tracker.open_named(
            pal, path, data_id, ns_hash, subject, handle, mode, share_mode,
        ) {
            Ok(_) => {
                self.last_error = 0;
                self.file_offsets.insert(handle, 0);
                Some(handle)
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                None
            }
        }
    }

    pub fn close_file(&mut self, handle: Handle) -> bool {
        match self.tracker.close_handle(handle) {
            Ok(_) => {
                self.last_error = 0;
                self.file_offsets.remove(&handle);
                true
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                false
            }
        }
    }

    pub fn rename_file(&mut self, old_path: &str, new_path: &str) -> bool {
        match self.tracker.rename_path(old_path, new_path) {
            Ok(_) => {
                self.last_error = 0;
                true
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                false
            }
        }
    }

    pub fn delete_file_mark(&mut self, handle: Handle) -> bool {
        match self.tracker.mark_delete_pending(handle) {
            Ok(()) => {
                self.last_error = 0;
                true
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                false
            }
        }
    }

    pub fn set_file_pointer(&mut self, handle: Handle, new_offset: u64) -> bool {
        if self.tracker.handle_data_id(handle).is_none() {
            self.last_error = 1;
            return false;
        }
        self.file_offsets.insert(handle, new_offset);
        self.last_error = 0;
        true
    }

    fn next_key(&mut self) -> RequestKey {
        self.seq += 1;
        RequestKey {
            boot_epoch: self.boot_epoch,
            domain_epoch: self.domain_epoch,
            seq: self.seq,
        }
    }

    pub fn submit_read(
        &mut self,
        pal: &mut dyn Pal,
        handle: Handle,
        len: u64,
    ) -> Option<RequestKey> {
        let offset = *self.file_offsets.get(&handle).unwrap_or(&0);
        let key = self.next_key();
        match self.tracker.submit(pal, key, handle, offset, len, false) {
            Ok(()) => {
                self.last_error = 0;
                Some(key)
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                None
            }
        }
    }

    pub fn submit_write(
        &mut self,
        pal: &mut dyn Pal,
        handle: Handle,
        len: u64,
    ) -> Option<RequestKey> {
        let offset = *self.file_offsets.get(&handle).unwrap_or(&0);
        let key = self.next_key();
        match self.tracker.submit(pal, key, handle, offset, len, true) {
            Ok(()) => {
                self.last_error = 0;
                Some(key)
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                None
            }
        }
    }

    pub fn cancel_io(&mut self, pal: &mut dyn Pal, key: RequestKey) -> Option<bool> {
        match self.tracker.request_cancel(pal, key) {
            Ok(v) => {
                self.last_error = 0;
                Some(v)
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                None
            }
        }
    }

    pub fn complete_io(&mut self, key: RequestKey, status: NtStatus, bytes: u64) -> Option<bool> {
        match self.tracker.complete(key, status, bytes) {
            Ok(v) => {
                self.last_error = 0;
                Some(v)
            }
            Err(s) => {
                self.last_error = nt_to_u32(s);
                None
            }
        }
    }

    pub fn create_iocp(&mut self, max_concurrency: u32) -> u64 {
        self.tracker.create_iocp(max_concurrency)
    }

    pub fn bind_iocp(&mut self, handle: Handle, iocp_id: u64, completion_key: u64) -> bool {
        match self.tracker.bind_iocp(handle, iocp_id, completion_key) {
            Ok(()) => {
                self.last_error = 0;
                true
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                false
            }
        }
    }

    pub fn get_queued_completion(&mut self, iocp_id: u64) -> Option<IocpPacket> {
        match self.tracker.pop_iocp(iocp_id) {
            Ok(v) => {
                self.last_error = 0;
                v
            }
            Err(status) => {
                self.last_error = nt_to_u32(status);
                None
            }
        }
    }

    pub fn handle_data_id(&self, handle: Handle) -> Option<u64> {
        self.tracker.handle_data_id(handle)
    }

    pub fn get_last_error(&self) -> u32 {
        self.last_error
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_abi::STATUS_SUCCESS;
    use rustnt_pal::{MockPal, ResourceRef};

    fn subject() -> SubjectRef {
        SubjectRef {
            task: ResourceRef {
                slot: 1,
                generation: 1,
            },
            exec_epoch: 0,
        }
    }

    #[test]
    fn win32_file_open_read_write_iocp_close() {
        let mut pal = MockPal::new();
        let mut fs = Win32FileSystem::new(1, 1, 1);
        let handle = fs
            .create_file(
                &mut pal,
                r"\Device\Harddisk0\file.txt",
                100,
                42,
                subject(),
                ObjectOpenMode::ReadWrite,
                WIN32_SHARE_ALL,
            )
            .expect("open");
        assert_eq!(fs.handle_data_id(handle), Some(100));
        assert!(fs.set_file_pointer(handle, 16));
        let iocp = fs.create_iocp(4);
        assert!(fs.bind_iocp(handle, iocp, 7));
        let read_key = fs.submit_read(&mut pal, handle, 16).expect("read");
        let write_key = fs.submit_write(&mut pal, handle, 16).expect("write");
        assert_eq!(fs.complete_io(read_key, STATUS_SUCCESS, 16), Some(true));
        assert_eq!(fs.complete_io(write_key, STATUS_SUCCESS, 16), Some(true));
        assert!(fs.close_file(handle));
        assert_eq!(fs.get_last_error(), 0);
    }

    #[test]
    fn win32_file_rename_preserves_handle_identity() {
        let mut pal = MockPal::new();
        let mut fs = Win32FileSystem::new(1, 1, 1);
        let handle = fs
            .create_file(
                &mut pal,
                r"\Device\Harddisk0\old.txt",
                200,
                43,
                subject(),
                ObjectOpenMode::ReadWrite,
                WIN32_SHARE_ALL,
            )
            .expect("open");
        assert!(fs.rename_file(r"\Device\Harddisk0\old.txt", r"\Device\Harddisk0\new.txt"));
        assert_eq!(fs.handle_data_id(handle), Some(200));
        assert!(fs.set_file_pointer(handle, 32));
        assert!(fs.close_file(handle));
    }

    #[test]
    fn win32_file_delete_pending_and_share_mode() {
        let mut pal = MockPal::new();
        let mut fs = Win32FileSystem::new(1, 1, 1);
        assert_eq!(
            WIN32_SHARE_ALL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
        );
        let handle = fs
            .create_file(
                &mut pal,
                r"\Device\Harddisk0\del.txt",
                300,
                44,
                subject(),
                ObjectOpenMode::ReadWrite,
                WIN32_SHARE_ALL,
            )
            .expect("open");
        assert!(fs.delete_file_mark(handle));
        assert!(fs.close_file(handle));
    }

    #[test]
    fn win32_file_cancel_vs_complete_single_iocp() {
        let mut pal = MockPal::new();
        let mut fs = Win32FileSystem::new(1, 1, 1);
        let handle = fs
            .create_file(
                &mut pal,
                r"\Device\Harddisk0\io.txt",
                400,
                45,
                subject(),
                ObjectOpenMode::ReadWrite,
                WIN32_SHARE_ALL,
            )
            .expect("open");
        let iocp = fs.create_iocp(1);
        assert!(fs.bind_iocp(handle, iocp, 9));
        let key1 = fs.submit_read(&mut pal, handle, 8).expect("read1");
        let key2 = fs.submit_read(&mut pal, handle, 8).expect("read2");
        assert_eq!(fs.cancel_io(&mut pal, key1), Some(true));
        assert_eq!(fs.complete_io(key2, STATUS_SUCCESS, 8), Some(true));
        assert!(fs.close_file(handle));
    }
}
