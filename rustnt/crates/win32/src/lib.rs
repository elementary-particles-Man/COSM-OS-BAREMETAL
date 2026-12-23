#![no_std]
extern crate alloc;

pub mod file_io;
pub mod gui;
pub mod winrust_shell;
pub use file_io::*;
pub use gui::*;
pub use winrust_shell::*;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use rustnt_abi::{Handle, NtStatus, DEFAULT_BUILD_PROFILE};
use rustnt_cm::RegValue;
use rustnt_core::{
    se::{Sid, Token},
    RustNtExecutive,
};
use rustnt_ke::WaitObjId;
use rustnt_loader::resolve_api_set;
use rustnt_mm::{SectionId, SectionKind, SectionManager, SectionMapRequest};
use rustnt_ntdll::{
    nt_allocate_virtual_memory, nt_close, nt_create_event, nt_create_key, nt_create_mutant,
    nt_create_section, nt_create_semaphore, nt_free_virtual_memory, nt_map_view_of_section,
    nt_query_value_key, nt_release_mutant, nt_release_semaphore, nt_reset_event, nt_set_event,
    nt_set_value_key, nt_terminate_process, nt_unmap_view_of_section, nt_wait_for_multiple_objects,
    nt_wait_for_single_object, rtl_nt_status_to_dos_error,
};
use rustnt_pal::{Pal, ResourceRef, SubjectRef};

pub const STD_INPUT_HANDLE: u64 = 0xFFFF_FFF6;
pub const STD_OUTPUT_HANDLE: u64 = 0xFFFF_FFF5;
pub const STD_ERROR_HANDLE: u64 = 0xFFFF_FFF4;
pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;

#[derive(Clone, Debug, Default)]
pub struct ConsoleBuffer {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdin: Vec<u8>,
}

impl ConsoleBuffer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn write_stdout(&mut self, bytes: &[u8]) {
        self.stdout.extend_from_slice(bytes);
    }
    pub fn write_stderr(&mut self, bytes: &[u8]) {
        self.stderr.extend_from_slice(bytes);
    }
    pub fn read_stdin(&mut self, max_len: usize) -> Vec<u8> {
        let n = max_len.min(self.stdin.len());
        let out: Vec<u8> = self.stdin.drain(..n).collect();
        out
    }
}

pub struct Win32Context {
    pub exec: RustNtExecutive,
    pub domain: ResourceRef,
    pub task: ResourceRef,
    pub pid: u64,
    pub tid: u64,
    pub last_error: u32,
    pub console: ConsoleBuffer,
    pub sections: SectionManager,
    pub loaded_modules: BTreeMap<String, BTreeMap<String, u64>>,
    registry: BTreeMap<(String, String), RegValue>,
}

impl Win32Context {
    pub fn bootstrap(
        pal: &mut dyn Pal,
        boot_epoch: u64,
        quota_pages: u64,
    ) -> Result<Self, NtStatus> {
        let mut exec = RustNtExecutive::new(boot_epoch, DEFAULT_BUILD_PROFILE);
        let domain = exec.boot(pal, quota_pages)?;
        let task = pal.task_create(domain)?;
        let token = Token {
            user: Sid::user(1000),
            groups: Vec::new(),
            privileges: BTreeSet::new(),
            exec_epoch: 0,
            cosm_user_sec: 1,
            cosm_exec_sec: 1,
            impersonation_level: None,
        };
        let (pid, _) = exec
            .ps
            .create_process(pal, &mut exec.ob, &mut exec.ke, 0, domain, token)?;
        let tid = 1;
        Ok(Self {
            exec,
            domain,
            task,
            pid,
            tid,
            last_error: ERROR_SUCCESS,
            console: ConsoleBuffer::new(),
            sections: SectionManager::new(),
            loaded_modules: BTreeMap::new(),
            registry: BTreeMap::new(),
        })
    }

    pub fn subject(&self) -> SubjectRef {
        SubjectRef {
            task: self.task,
            exec_epoch: 0,
        }
    }

    pub fn get_last_error(&self) -> u32 {
        self.last_error
    }

    pub fn set_last_error(&mut self, err: u32) {
        self.last_error = err;
    }

    pub fn virtual_alloc(&mut self, pal: &mut dyn Pal, addr: u64, size: u64) -> Option<u64> {
        if size == 0 {
            self.set_last_error(ERROR_INVALID_HANDLE);
            return None;
        }
        let subject = self.subject();
        match nt_allocate_virtual_memory(
            &mut self.exec,
            pal,
            subject,
            self.pid,
            self.tid,
            addr,
            size,
        ) {
            Ok(base) => Some(base),
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                None
            }
        }
    }

    pub fn virtual_free(&mut self, pal: &mut dyn Pal, addr: u64) -> bool {
        if addr == 0 {
            self.set_last_error(ERROR_INVALID_HANDLE);
            return false;
        }
        let subject = self.subject();
        match nt_free_virtual_memory(&mut self.exec, pal, subject, self.pid, self.tid, addr) {
            Ok(_) => true,
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                false
            }
        }
    }

    pub fn close_handle(&mut self, pal: &mut dyn Pal, handle: Handle) -> bool {
        let subject = self.subject();
        match nt_close(&mut self.exec, pal, subject, self.pid, self.tid, handle) {
            Ok(_) => true,
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                false
            }
        }
    }

    pub fn create_event(
        &mut self,
        pal: &mut dyn Pal,
        manual_reset: bool,
        initial_state: bool,
    ) -> Option<Handle> {
        let subject = self.subject();
        match nt_create_event(
            &mut self.exec,
            pal,
            subject,
            self.pid,
            self.tid,
            manual_reset,
            initial_state,
        ) {
            Ok(h) => Some(h),
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                None
            }
        }
    }

    pub fn create_sync_event(&mut self, manual_reset: bool, initial_state: bool) -> WaitObjId {
        self.exec.ke.create_event(manual_reset, initial_state)
    }

    pub fn set_event(&mut self, pal: &mut dyn Pal, wait_id: WaitObjId) -> bool {
        match nt_set_event(&mut self.exec, pal, wait_id) {
            Ok(_) => true,
            Err(status) => {
                self.set_last_error(status as u32);
                false
            }
        }
    }

    pub fn reset_event(&mut self, wait_id: WaitObjId) -> bool {
        match nt_reset_event(&mut self.exec, wait_id) {
            Ok(_) => true,
            Err(status) => {
                self.set_last_error(status as u32);
                false
            }
        }
    }

    pub fn create_mutex(&mut self, initial_owner: bool) -> WaitObjId {
        nt_create_mutant(
            &mut self.exec,
            if initial_owner { Some(self.tid) } else { None },
        )
    }

    pub fn release_mutex(&mut self, pal: &mut dyn Pal, wait_id: WaitObjId) -> bool {
        match nt_release_mutant(&mut self.exec, pal, wait_id, self.tid) {
            Ok(_) => true,
            Err(status) => {
                self.set_last_error(status as u32);
                false
            }
        }
    }

    pub fn create_semaphore(&mut self, initial: i32, max: i32) -> Option<WaitObjId> {
        if initial < 0 || max <= 0 || initial > max {
            self.set_last_error(ERROR_INVALID_HANDLE);
            return None;
        }
        match nt_create_semaphore(&mut self.exec, initial, max) {
            Ok(id) => id,
            Err(status) => {
                self.set_last_error(status as u32);
                None
            }
        }
    }

    pub fn release_semaphore(
        &mut self,
        pal: &mut dyn Pal,
        wait_id: WaitObjId,
        count: i32,
    ) -> Option<i32> {
        match nt_release_semaphore(&mut self.exec, pal, wait_id, count) {
            Ok(v) => Some(v),
            Err(status) => {
                self.set_last_error(status as u32);
                None
            }
        }
    }

    pub fn wait_for_single_object(
        &mut self,
        pal: &mut dyn Pal,
        wait_id: WaitObjId,
        deadline_ns: Option<u64>,
    ) -> Result<NtStatus, NtStatus> {
        nt_wait_for_single_object(
            &mut self.exec,
            pal,
            self.task,
            self.tid,
            wait_id,
            false,
            deadline_ns,
        )
    }

    pub fn wait_for_multiple_objects(
        &mut self,
        pal: &mut dyn Pal,
        wait_ids: Vec<WaitObjId>,
        wait_all: bool,
        deadline_ns: Option<u64>,
    ) -> Result<NtStatus, NtStatus> {
        nt_wait_for_multiple_objects(
            &mut self.exec,
            pal,
            self.task,
            self.tid,
            wait_ids,
            wait_all,
            false,
            deadline_ns,
        )
    }

    pub fn reg_create_key(&mut self, path: &str, data_id: u64) -> Option<u64> {
        match nt_create_key(&mut self.exec, path, data_id) {
            Ok(_) => Some(data_id),
            Err(status) => {
                self.set_last_error(status as u32);
                None
            }
        }
    }

    pub fn reg_set_value(
        &mut self,
        pal: &mut dyn Pal,
        path: &str,
        name: &str,
        value: RegValue,
        expected_gen: u64,
    ) -> Option<u64> {
        match nt_set_value_key(&mut self.exec, pal, path, name, value.clone(), expected_gen) {
            Ok(_) => {
                self.registry
                    .insert((path.to_string(), name.to_string()), value);
                Some(expected_gen + 1)
            }
            Err(status) => {
                self.set_last_error(status as u32);
                None
            }
        }
    }

    pub fn reg_query_value(&mut self, path: &str, name: &str) -> Option<&RegValue> {
        let _ = nt_query_value_key(&mut self.exec, path, name);
        self.registry.get(&(path.to_string(), name.to_string()))
    }

    pub fn write_console(&mut self, std_handle: u64, text: &str) -> bool {
        match std_handle {
            STD_OUTPUT_HANDLE => {
                self.console.write_stdout(text.as_bytes());
                true
            }
            STD_ERROR_HANDLE => {
                self.console.write_stderr(text.as_bytes());
                true
            }
            STD_INPUT_HANDLE => {
                self.console.stdin.extend_from_slice(text.as_bytes());
                true
            }
            _ => {
                self.set_last_error(ERROR_INVALID_HANDLE);
                false
            }
        }
    }

    pub fn create_section(
        &mut self,
        kind: SectionKind,
        size: u64,
        data_id: Option<u64>,
        epoch: u64,
    ) -> Option<SectionId> {
        match nt_create_section(&mut self.sections, kind, size, data_id, epoch) {
            Ok(id) => Some(id),
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                None
            }
        }
    }

    pub fn map_section(&mut self, pal: &mut dyn Pal, req: &SectionMapRequest) -> Option<u64> {
        match nt_map_view_of_section(&mut self.exec, pal, &mut self.sections, self.pid, req) {
            Ok(base) => Some(base),
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                None
            }
        }
    }

    pub fn unmap_section(&mut self, pal: &mut dyn Pal, id: SectionId, base: u64) -> bool {
        match nt_unmap_view_of_section(&mut self.exec, pal, &mut self.sections, self.pid, id, base)
        {
            Ok(_) => true,
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                false
            }
        }
    }

    pub fn register_module_export(&mut self, dll_name: &str, symbol: &str, addr: u64) {
        self.loaded_modules
            .entry(dll_name.to_ascii_lowercase())
            .or_default()
            .insert(symbol.to_string(), addr);
    }

    pub fn get_proc_address(&mut self, dll_name: &str, symbol: &str) -> Option<u64> {
        let resolved = resolve_api_set(dll_name);
        if let Some(m) = self.loaded_modules.get(&resolved) {
            if let Some(&addr) = m.get(symbol) {
                return Some(addr);
            }
        }
        let lower = dll_name.to_ascii_lowercase();
        if let Some(m) = self.loaded_modules.get(&lower) {
            if let Some(&addr) = m.get(symbol) {
                return Some(addr);
            }
        }
        self.set_last_error(ERROR_PROC_NOT_FOUND);
        None
    }

    pub fn get_current_process_id(&self) -> u64 {
        self.pid
    }

    pub fn get_current_thread_id(&self) -> u64 {
        self.tid
    }

    pub fn exit_process(&mut self, pal: &mut dyn Pal, exit_code: u32) -> bool {
        let subject = self.subject();
        match nt_terminate_process(
            &mut self.exec,
            pal,
            subject,
            self.pid,
            self.tid,
            exit_code as i32,
        ) {
            Ok(_) => true,
            Err(status) => {
                self.set_last_error(rtl_nt_status_to_dos_error(status));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_cm::RegValueType;
    use rustnt_pal::{MockPal, VmProtection};

    #[test]
    fn win32_bootstrap_vm_sync_console_registry_exit() {
        let mut pal = MockPal::new();
        let mut ctx = Win32Context::bootstrap(&mut pal, 1, 1024).unwrap();
        assert_eq!(ctx.get_current_process_id(), 4);
        assert_eq!(ctx.get_current_thread_id(), 1);
        let base = ctx.virtual_alloc(&mut pal, 0x10000, 4096).unwrap();
        assert!(ctx.virtual_free(&mut pal, base));
        let ev = ctx.create_sync_event(true, false);
        assert!(ctx.set_event(&mut pal, ev));
        assert!(ctx.reset_event(ev));
        let m = ctx.create_mutex(true);
        assert!(ctx.release_mutex(&mut pal, m));
        let sem = ctx.create_semaphore(0, 1).unwrap();
        assert_eq!(ctx.release_semaphore(&mut pal, sem, 1), Some(0));
        assert!(ctx.write_console(STD_OUTPUT_HANDLE, "hello"));
        assert_eq!(ctx.console.stdout, b"hello".to_vec());
        ctx.reg_create_key("HKLM\\Test", 42);
        let v = RegValue {
            value_type: RegValueType::Sz,
            data: alloc::vec![1, 2, 3],
        };
        assert!(ctx
            .reg_set_value(&mut pal, "HKLM\\Test", "Val", v, 0)
            .is_some());
        assert!(ctx.reg_query_value("HKLM\\Test", "Val").is_some());
        assert!(ctx.exit_process(&mut pal, 0));
    }

    #[test]
    fn win32_get_proc_address_via_api_set() {
        let mut pal = MockPal::new();
        let mut ctx = Win32Context::bootstrap(&mut pal, 1, 1024).unwrap();
        ctx.register_module_export("kernel32.dll", "GetLastError", 0x1234);
        ctx.register_module_export("kernelbase.dll", "CreateFileW", 0x5678);
        assert_eq!(
            ctx.get_proc_address("kernel32.dll", "GetLastError"),
            Some(0x1234)
        );
        assert_eq!(
            ctx.get_proc_address("api-ms-win-core-file-l1-1-0.dll", "CreateFileW"),
            Some(0x5678)
        );
        assert_eq!(ctx.get_proc_address("kernel32.dll", "Missing"), None);
        assert_eq!(ctx.get_last_error(), ERROR_PROC_NOT_FOUND);
    }

    #[test]
    fn win32_last_error_updated_on_failure() {
        let mut pal = MockPal::new();
        let mut ctx = Win32Context::bootstrap(&mut pal, 1, 1024).unwrap();
        assert_eq!(ctx.get_last_error(), ERROR_SUCCESS);
        assert!(!ctx.write_console(999, "x"));
        assert_eq!(ctx.get_last_error(), ERROR_INVALID_HANDLE);
        ctx.set_last_error(42);
        assert_eq!(ctx.get_last_error(), 42);
    }

    #[test]
    fn win32_section_map_and_unmap() {
        let mut pal = MockPal::new();
        let mut ctx = Win32Context::bootstrap(&mut pal, 1, 1024).unwrap();
        let id = ctx
            .create_section(SectionKind::Image, 4096, Some(7), 1)
            .unwrap();
        let req = SectionMapRequest {
            section_id: id,
            base: 0x20000,
            offset: 0,
            length: 4096,
            prot: VmProtection::ReadWrite,
            shared: false,
            cow: false,
            authority_epoch: 0,
        };
        let base = ctx.map_section(&mut pal, &req).unwrap();
        assert!(ctx.unmap_section(&mut pal, id, base));
    }
}
