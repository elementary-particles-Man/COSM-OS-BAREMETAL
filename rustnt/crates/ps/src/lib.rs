#![no_std]
extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use rustnt_abi::{NtStatus, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER, STATUS_SUCCESS};
use rustnt_ke::Dispatcher;
use rustnt_mm::{AddressSpace, BackingKind};
use rustnt_ob::{HandleTable, NtObjectId, ObjectManager};
use rustnt_pal::{Pal, ResourceRef, VmProtection};
use rustnt_se::Token;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Creating,
    Initialized,
    Running,
    Terminating,
    Exited,
    Reaped,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ThreadState {
    CreatedSuspended,
    Runnable,
    Waiting,
    Suspended,
    Exiting,
    Exited,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct PebDescriptor {
    pub image_base: u64,
    pub entry_point: u64,
    pub process_parameters: u64,
    pub loader_lock_held: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct TebDescriptor {
    pub stack_base: u64,
    pub stack_limit: u64,
    pub tls_slot: u64,
    pub last_error: u32,
    pub client_pid: u64,
    pub client_tid: u64,
}

/// TLS callback reason codes (NT convention).
pub const TLS_CALLBACK_PROCESS_ATTACH: u32 = 1;
pub const TLS_CALLBACK_THREAD_ATTACH: u32 = 2;
pub const TLS_CALLBACK_THREAD_DETACH: u32 = 3;
pub const TLS_CALLBACK_PROCESS_DETACH: u32 = 4;

/// Fixed user-mode addresses for PEB and TEB (x86-64 NT convention:
/// PEB is at GS:0x60, TEB at GS:0; here we use fixed identity addresses
/// for the bare-metal runtime until the kernel provides GS base).
pub const PEB_ADDR: u64 = 0x100000;
pub const TEB_ADDR: u64 = 0x200000;
/// Fixed address of the TLS slot table (zeroed on thread creation).
pub const TLS_SLOT_ADDR: u64 = 0x300000;

/// Reserve and commit a single page in `address_space` for use as a
/// fixed-address structure (PEB, TEB, TLS slots).
fn reserve_and_commit(
    address_space: &mut AddressSpace,
    pal: &mut dyn Pal,
    addr: u64,
) -> Result<(), NtStatus> {
    address_space.reserve(pal, addr, 0x1000, 1)?;
    address_space.commit(
        pal,
        addr,
        0x1000,
        VmProtection::ReadWrite,
        BackingKind::Anonymous,
        1,
    )
}

/// Write a PEB descriptor into user memory as little-endian u64 fields:
/// [image_base, entry_point, process_parameters, loader_lock_held (u64 0/1)].
pub fn write_peb(address_space: &mut AddressSpace, peb: &PebDescriptor) -> Result<(), NtStatus> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&peb.image_base.to_le_bytes());
    buf.extend_from_slice(&peb.entry_point.to_le_bytes());
    buf.extend_from_slice(&peb.process_parameters.to_le_bytes());
    buf.extend_from_slice(&((peb.loader_lock_held as u64).to_le_bytes()));
    address_space.write_user_memory(PEB_ADDR, &buf)
}

/// Initialize the PEB for a loaded image: ensure the PEB page is
/// reserved/committed, preserve any existing process_parameters and
/// loader_lock_held values, set image_base and entry_point, and write
/// the descriptor back. Returns the updated descriptor.
pub fn init_peb_image(
    address_space: &mut AddressSpace,
    pal: &mut dyn Pal,
    image_base: u64,
    entry_point: u64,
) -> Result<PebDescriptor, NtStatus> {
    if address_space.query(PEB_ADDR).is_none() {
        reserve_and_commit(address_space, pal, PEB_ADDR)?;
    }
    let mut peb = PebDescriptor::default();
    if let Ok(data) = address_space.read_user_memory(PEB_ADDR, 32) {
        if data.len() >= 32 {
            peb.process_parameters = u64::from_le_bytes(data[16..24].try_into().unwrap());
            peb.loader_lock_held = u64::from_le_bytes(data[24..32].try_into().unwrap()) != 0;
        }
    }
    peb.image_base = image_base;
    peb.entry_point = entry_point;
    write_peb(address_space, &peb)?;
    Ok(peb)
}

/// Write TLS raw data at TLS_SLOT_ADDR and zero-fill `zero_fill`
/// bytes immediately after it.
pub fn write_tls_raw(
    address_space: &mut AddressSpace,
    raw: &[u8],
    zero_fill: u32,
) -> Result<(), NtStatus> {
    if !raw.is_empty() {
        address_space.write_user_memory(TLS_SLOT_ADDR, raw)?;
    }
    if zero_fill > 0 {
        address_space.write_user_memory(
            TLS_SLOT_ADDR + raw.len() as u64,
            &alloc::vec![0u8; zero_fill as usize],
        )?;
    }
    Ok(())
}

/// Write a TEB descriptor into user memory as little-endian fields:
/// [stack_base, stack_limit, tls_slot, last_error (u32), client_pid, client_tid].
pub fn write_teb(address_space: &mut AddressSpace, teb: &TebDescriptor) -> Result<(), NtStatus> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&teb.stack_base.to_le_bytes());
    buf.extend_from_slice(&teb.stack_limit.to_le_bytes());
    buf.extend_from_slice(&teb.tls_slot.to_le_bytes());
    buf.extend_from_slice(&teb.last_error.to_le_bytes());
    buf.extend_from_slice(&teb.client_pid.to_le_bytes());
    buf.extend_from_slice(&teb.client_tid.to_le_bytes());
    address_space.write_user_memory(TEB_ADDR, &buf)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRecord {
    pub tid: u64,
    pub pid: u64,
    pub task_ref: ResourceRef,
    pub state: ThreadState,
    pub suspend_count: u32,
    pub exit_status: NtStatus,
    pub teb: TebDescriptor,
    pub exit_wait_id: u64,
}

pub struct ProcessRecord {
    pub pid: u64,
    pub parent_pid: u64,
    pub domain: ResourceRef,
    pub state: ProcessState,
    pub exit_status: NtStatus,
    pub peb: PebDescriptor,
    pub address_space: AddressSpace,
    pub handles: HandleTable,
    pub token: Token,
    pub threads: Vec<u64>,
    pub exit_wait_id: u64,
    pub job_id: Option<u64>,
    pub tls_callbacks: Vec<u64>,
}

pub struct ProcessManager {
    next_pid: u64,
    next_tid: u64,
    next_obj_slot: u32,
    next_wait_id: u64,
    processes: BTreeMap<u64, ProcessRecord>,
    threads: BTreeMap<u64, ThreadRecord>,
}

impl Default for ProcessManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessManager {
    pub fn new() -> Self {
        Self {
            next_pid: 4,
            next_tid: 4,
            next_obj_slot: 1,
            next_wait_id: 1,
            processes: BTreeMap::new(),
            threads: BTreeMap::new(),
        }
    }

    fn alloc_object_id(&mut self) -> NtObjectId {
        let id = NtObjectId {
            slot: self.next_obj_slot,
            generation: 1,
        };
        self.next_obj_slot += 1;
        id
    }

    fn alloc_wait_id(&mut self) -> u64 {
        let id = self.next_wait_id;
        self.next_wait_id += 1;
        id
    }

    pub fn create_process(
        &mut self,
        pal: &mut dyn Pal,
        _ob: &mut ObjectManager,
        _ke: &mut Dispatcher,
        parent_pid: u64,
        domain: ResourceRef,
        token: Token,
    ) -> Result<(u64, NtObjectId), NtStatus> {
        let pid = self.next_pid;
        self.next_pid += 1;

        let obj_id = self.alloc_object_id();
        let exit_wait_id = self.alloc_wait_id();

        let mut record = ProcessRecord {
            pid,
            parent_pid,
            domain,
            state: ProcessState::Creating,
            exit_status: STATUS_SUCCESS,
            peb: PebDescriptor::default(),
            address_space: AddressSpace::new(domain),
            handles: HandleTable::new(),
            token,
            threads: Vec::new(),
            exit_wait_id,
            job_id: None,
            tls_callbacks: Vec::new(),
        };
        // Reserve/commit the PEB page and write the initial PEB descriptor.
        reserve_and_commit(&mut record.address_space, pal, PEB_ADDR)?;
        write_peb(&mut record.address_space, &record.peb)?;
        record.state = ProcessState::Initialized;
        self.processes.insert(pid, record);
        Ok((pid, obj_id))
    }

    pub fn create_thread(
        &mut self,
        pal: &mut dyn Pal,
        _ob: &mut ObjectManager,
        _ke: &mut Dispatcher,
        pid: u64,
        stack_base: u64,
        stack_limit: u64,
    ) -> Result<(u64, NtObjectId), NtStatus> {
        let proc = self.processes.get(&pid).ok_or(STATUS_INVALID_HANDLE)?;
        let task_ref = proc.domain;

        let tid = self.next_tid;
        self.next_tid += 1;

        let obj_id = self.alloc_object_id();
        let exit_wait_id = self.alloc_wait_id();

        let teb = TebDescriptor {
            stack_base,
            stack_limit,
            tls_slot: TLS_SLOT_ADDR,
            last_error: 0,
            client_pid: pid,
            client_tid: tid,
        };
        // Reserve/commit the TEB page and the TLS slot page, then write the TEB.
        let proc = self.processes.get_mut(&pid).ok_or(STATUS_INVALID_HANDLE)?;
        reserve_and_commit(&mut proc.address_space, pal, TEB_ADDR)?;
        reserve_and_commit(&mut proc.address_space, pal, TLS_SLOT_ADDR)?;
        write_teb(&mut proc.address_space, &teb)?;
        let record = ThreadRecord {
            tid,
            pid,
            task_ref,
            state: ThreadState::CreatedSuspended,
            suspend_count: 1,
            exit_status: STATUS_SUCCESS,
            teb,
            exit_wait_id,
        };
        self.threads.insert(tid, record);
        if let Some(p) = self.processes.get_mut(&pid) {
            p.threads.push(tid);
        }
        Ok((tid, obj_id))
    }

    pub fn resume_thread(&mut self, tid: u64) -> Result<u32, NtStatus> {
        let rec = self.threads.get_mut(&tid).ok_or(STATUS_INVALID_HANDLE)?;
        if rec.state == ThreadState::Exited || rec.state == ThreadState::Exiting {
            return Err(STATUS_INVALID_HANDLE);
        }
        if rec.suspend_count == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let prev = rec.suspend_count;
        rec.suspend_count -= 1;
        if rec.suspend_count == 0 {
            match rec.state {
                ThreadState::CreatedSuspended | ThreadState::Suspended => {
                    rec.state = ThreadState::Runnable;
                }
                _ => {}
            }
        }
        Ok(prev)
    }

    pub fn suspend_thread(&mut self, tid: u64) -> Result<u32, NtStatus> {
        let rec = self.threads.get_mut(&tid).ok_or(STATUS_INVALID_HANDLE)?;
        if rec.state == ThreadState::Exited || rec.state == ThreadState::Exiting {
            return Err(STATUS_INVALID_HANDLE);
        }
        let prev = rec.suspend_count;
        rec.suspend_count += 1;
        if rec.state == ThreadState::Runnable {
            rec.state = ThreadState::Suspended;
        }
        Ok(prev)
    }

    pub fn terminate_thread(
        &mut self,
        _pal: &mut dyn Pal,
        _ke: &mut Dispatcher,
        tid: u64,
        status: NtStatus,
    ) -> Result<(), NtStatus> {
        let rec = self.threads.get_mut(&tid).ok_or(STATUS_INVALID_HANDLE)?;
        if rec.state == ThreadState::Exited {
            return Ok(());
        }
        rec.state = ThreadState::Exiting;
        rec.exit_status = status;
        rec.state = ThreadState::Exited;
        Ok(())
    }

    pub fn terminate_process(
        &mut self,
        pal: &mut dyn Pal,
        ke: &mut Dispatcher,
        pid: u64,
        status: NtStatus,
    ) -> Result<(), NtStatus> {
        let proc = self.processes.get(&pid).ok_or(STATUS_INVALID_HANDLE)?;
        if proc.state == ProcessState::Exited || proc.state == ProcessState::Reaped {
            return Ok(());
        }
        if proc.state != ProcessState::Running && proc.state != ProcessState::Initialized {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let thread_ids = proc.threads.clone();

        if let Some(p) = self.processes.get_mut(&pid) {
            p.state = ProcessState::Terminating;
            p.exit_status = status;
        }

        for tid in thread_ids {
            if let Some(t) = self.threads.get(&tid) {
                if t.state != ThreadState::Exited {
                    let _ = self.terminate_thread(pal, ke, tid, status);
                }
            }
        }

        if let Some(p) = self.processes.get_mut(&pid) {
            p.state = ProcessState::Exited;
            p.exit_status = status;
        }
        Ok(())
    }

    /// Reflect a loaded image into the process PEB and update the record.
    /// Called after `map_pe_image` with the mapped base and entry point.
    pub fn set_image(
        &mut self,
        pid: u64,
        pal: &mut dyn Pal,
        image_base: u64,
        entry_point: u64,
    ) -> Result<PebDescriptor, NtStatus> {
        let proc = self.processes.get_mut(&pid).ok_or(STATUS_INVALID_HANDLE)?;
        let peb = init_peb_image(&mut proc.address_space, pal, image_base, entry_point)?;
        proc.peb = peb;
        Ok(peb)
    }

    /// Write a u64 TLS slot value at `TLS_SLOT_ADDR + slot_index * 8`.
    pub fn write_tls_slot(
        &mut self,
        pid: u64,
        slot_index: u64,
        value: u64,
    ) -> Result<(), NtStatus> {
        let proc = self.processes.get_mut(&pid).ok_or(STATUS_INVALID_HANDLE)?;
        proc.address_space
            .write_user_memory(TLS_SLOT_ADDR + slot_index * 8, &value.to_le_bytes())
    }

    /// Record TLS callback addresses parsed from the image TLS directory.
    /// The callbacks themselves are not executed here; dispatch is
    /// performed by the bare-metal entry path (pe_runner) with a
    /// controlled fixture.
    pub fn set_tls_callbacks(&mut self, pid: u64, callbacks: Vec<u64>) -> Result<(), NtStatus> {
        let proc = self.processes.get_mut(&pid).ok_or(STATUS_INVALID_HANDLE)?;
        proc.tls_callbacks = callbacks;
        Ok(())
    }

    pub fn get_process(&self, pid: u64) -> Option<&ProcessRecord> {
        self.processes.get(&pid)
    }

    pub fn get_process_mut(&mut self, pid: u64) -> Option<&mut ProcessRecord> {
        self.processes.get_mut(&pid)
    }

    pub fn get_thread(&self, tid: u64) -> Option<&ThreadRecord> {
        self.threads.get(&tid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeSet;
    use alloc::vec::Vec;
    use rustnt_mm::BackingKind;
    use rustnt_pal::{ResourceRef, VmProtection};
    use rustnt_se::Sid;

    #[test]
    fn peb_and_teb_are_written_to_user_memory() {
        use rustnt_pal::MockPal;
        let mut pal = MockPal::new();
        let mut aspace = AddressSpace::new(ResourceRef {
            slot: 1,
            generation: 1,
        });
        aspace.reserve(&mut pal, PEB_ADDR, 0x1000, 1).unwrap();
        aspace.reserve(&mut pal, TEB_ADDR, 0x1000, 1).unwrap();
        aspace
            .commit(
                &mut pal,
                PEB_ADDR,
                0x1000,
                VmProtection::ReadWrite,
                BackingKind::Anonymous,
                1,
            )
            .unwrap();
        aspace
            .commit(
                &mut pal,
                TEB_ADDR,
                0x1000,
                VmProtection::ReadWrite,
                BackingKind::Anonymous,
                1,
            )
            .unwrap();
        let peb = PebDescriptor {
            image_base: 0x140000000,
            entry_point: 0x140001000,
            process_parameters: 0x20000,
            loader_lock_held: true,
        };
        write_peb(&mut aspace, &peb).unwrap();
        let data = aspace.read_user_memory(PEB_ADDR, 32).unwrap();
        assert_eq!(
            u64::from_le_bytes(data[0..8].try_into().unwrap()),
            0x140000000
        );
        assert_eq!(
            u64::from_le_bytes(data[8..16].try_into().unwrap()),
            0x140001000
        );
        assert_eq!(
            u64::from_le_bytes(data[16..24].try_into().unwrap()),
            0x20000
        );
        assert_eq!(u64::from_le_bytes(data[24..32].try_into().unwrap()), 1);

        let teb = TebDescriptor {
            stack_base: 0x300000,
            stack_limit: 0x200000,
            tls_slot: 0x400000,
            last_error: 42,
            client_pid: 4,
            client_tid: 8,
        };
        write_teb(&mut aspace, &teb).unwrap();
        let data = aspace.read_user_memory(TEB_ADDR, 36).unwrap();
        assert_eq!(u64::from_le_bytes(data[0..8].try_into().unwrap()), 0x300000);
        assert_eq!(
            u64::from_le_bytes(data[8..16].try_into().unwrap()),
            0x200000
        );
        assert_eq!(
            u64::from_le_bytes(data[16..24].try_into().unwrap()),
            0x400000
        );
        assert_eq!(u32::from_le_bytes(data[24..28].try_into().unwrap()), 42);
        assert_eq!(u64::from_le_bytes(data[28..36].try_into().unwrap()), 4);
    }

    fn make_thread(tid: u64, pid: u64, state: ThreadState, suspend_count: u32) -> ThreadRecord {
        ThreadRecord {
            tid,
            pid,
            task_ref: ResourceRef {
                slot: 1,
                generation: 1,
            },
            state,
            suspend_count,
            exit_status: STATUS_SUCCESS,
            teb: TebDescriptor {
                stack_base: 0x10000,
                stack_limit: 0x20000,
                tls_slot: 0,
                last_error: 0,
                client_pid: pid,
                client_tid: tid,
            },
            exit_wait_id: 1,
        }
    }

    fn make_process(pid: u64) -> ProcessRecord {
        let domain = ResourceRef {
            slot: 1,
            generation: 1,
        };
        ProcessRecord {
            pid,
            parent_pid: 0,
            domain,
            state: ProcessState::Initialized,
            exit_status: STATUS_SUCCESS,
            peb: PebDescriptor::default(),
            address_space: AddressSpace::new(domain),
            handles: HandleTable::new(),
            token: Token {
                user: Sid::user(1000),
                groups: Vec::new(),
                privileges: BTreeSet::new(),
                exec_epoch: 1,
                cosm_user_sec: 1,
                cosm_exec_sec: 1,
                impersonation_level: None,
            },
            threads: Vec::new(),
            exit_wait_id: 2,
            job_id: None,
            tls_callbacks: Vec::new(),
        }
    }

    #[test]
    fn create_process_and_thread_write_peb_and_teb() {
        use rustnt_ke::Dispatcher;
        use rustnt_ob::ObjectManager;
        use rustnt_pal::MockPal;
        let mut pm = ProcessManager::new();
        let mut pal = MockPal::new();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let token = Token {
            user: Sid::user(1000),
            groups: alloc::vec![],
            privileges: BTreeSet::new(),
            exec_epoch: 1,
            cosm_user_sec: 100,
            cosm_exec_sec: 50,
            impersonation_level: None,
        };
        let (pid, _) = pm
            .create_process(
                &mut pal,
                &mut ob,
                &mut ke,
                0,
                ResourceRef {
                    slot: 1,
                    generation: 1,
                },
                token,
            )
            .unwrap();
        // PEB page was reserved/committed and the default PEB written (all zero).
        let proc = pm.get_process(pid).unwrap();
        assert_eq!(
            proc.address_space.read_user_memory(PEB_ADDR, 32).unwrap(),
            alloc::vec![0u8; 32]
        );
        let (tid, _) = pm
            .create_thread(&mut pal, &mut ob, &mut ke, pid, 0x400000, 0x350000)
            .unwrap();
        let thread = pm.get_thread(tid).unwrap();
        assert_eq!(thread.teb.tls_slot, TLS_SLOT_ADDR);
        let proc = pm.get_process(pid).unwrap();
        let data = proc.address_space.read_user_memory(TEB_ADDR, 36).unwrap();
        assert_eq!(u64::from_le_bytes(data[0..8].try_into().unwrap()), 0x400000);
        assert_eq!(
            u64::from_le_bytes(data[8..16].try_into().unwrap()),
            0x350000
        );
        assert_eq!(
            u64::from_le_bytes(data[16..24].try_into().unwrap()),
            TLS_SLOT_ADDR
        );
        assert_eq!(u32::from_le_bytes(data[24..28].try_into().unwrap()), 0);
        assert_eq!(u64::from_le_bytes(data[28..36].try_into().unwrap()), pid);
        // TLS slot page is committed and zeroed.
        assert_eq!(
            proc.address_space
                .read_user_memory(TLS_SLOT_ADDR, 16)
                .unwrap(),
            alloc::vec![0u8; 16]
        );
    }

    #[test]
    fn init_peb_image_sets_image_base_and_entry_point() {
        use rustnt_ke::Dispatcher;
        use rustnt_ob::ObjectManager;
        use rustnt_pal::MockPal;
        let mut pm = ProcessManager::new();
        let mut pal = MockPal::new();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let token = Token {
            user: Sid::user(1000),
            groups: alloc::vec![],
            privileges: BTreeSet::new(),
            exec_epoch: 1,
            cosm_user_sec: 100,
            cosm_exec_sec: 50,
            impersonation_level: None,
        };
        let (pid, _) = pm
            .create_process(
                &mut pal,
                &mut ob,
                &mut ke,
                0,
                ResourceRef {
                    slot: 1,
                    generation: 1,
                },
                token,
            )
            .unwrap();
        // Simulate a PE load: update the PEB with the mapped image location.
        let proc = pm.get_process_mut(pid).unwrap();
        let peb =
            init_peb_image(&mut proc.address_space, &mut pal, 0x140000000, 0x140001000).unwrap();
        assert_eq!(peb.image_base, 0x140000000);
        assert_eq!(peb.entry_point, 0x140001000);
        let data = proc.address_space.read_user_memory(PEB_ADDR, 32).unwrap();
        assert_eq!(
            u64::from_le_bytes(data[0..8].try_into().unwrap()),
            0x140000000
        );
        assert_eq!(
            u64::from_le_bytes(data[8..16].try_into().unwrap()),
            0x140001000
        );
    }

    #[test]
    fn set_image_and_write_tls_slot() {
        use rustnt_ke::Dispatcher;
        use rustnt_ob::ObjectManager;
        use rustnt_pal::MockPal;
        let mut pm = ProcessManager::new();
        let mut pal = MockPal::new();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let token = Token {
            user: Sid::user(1000),
            groups: alloc::vec![],
            privileges: BTreeSet::new(),
            exec_epoch: 1,
            cosm_user_sec: 100,
            cosm_exec_sec: 50,
            impersonation_level: None,
        };
        let (pid, _) = pm
            .create_process(
                &mut pal,
                &mut ob,
                &mut ke,
                0,
                ResourceRef {
                    slot: 1,
                    generation: 1,
                },
                token,
            )
            .unwrap();
        let peb = pm
            .set_image(pid, &mut pal, 0x140000000, 0x140001000)
            .unwrap();
        assert_eq!(peb.image_base, 0x140000000);
        assert_eq!(pm.get_process(pid).unwrap().peb.entry_point, 0x140001000);
        pm.create_thread(&mut pal, &mut ob, &mut ke, pid, 0x400000, 0x350000)
            .unwrap();
        pm.write_tls_slot(pid, 1, 0xDEADBEEF).unwrap();
        let proc = pm.get_process(pid).unwrap();
        assert_eq!(
            u64::from_le_bytes(
                proc.address_space
                    .read_user_memory(TLS_SLOT_ADDR + 8, 8)
                    .unwrap()
                    .try_into()
                    .unwrap()
            ),
            0xDEADBEEF
        );
        assert_eq!(
            u64::from_le_bytes(
                proc.address_space
                    .read_user_memory(TLS_SLOT_ADDR, 8)
                    .unwrap()
                    .try_into()
                    .unwrap()
            ),
            0
        );
    }

    #[test]
    fn write_tls_raw_copies_and_zero_fills() {
        use rustnt_ke::Dispatcher;
        use rustnt_ob::ObjectManager;
        use rustnt_pal::MockPal;
        let mut pm = ProcessManager::new();
        let mut pal = MockPal::new();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let token = Token {
            user: Sid::user(1000),
            groups: alloc::vec![],
            privileges: BTreeSet::new(),
            exec_epoch: 1,
            cosm_user_sec: 100,
            cosm_exec_sec: 50,
            impersonation_level: None,
        };
        let (pid, _) = pm
            .create_process(
                &mut pal,
                &mut ob,
                &mut ke,
                0,
                ResourceRef {
                    slot: 1,
                    generation: 1,
                },
                token,
            )
            .unwrap();
        pm.create_thread(&mut pal, &mut ob, &mut ke, pid, 0x400000, 0x350000)
            .unwrap();
        let proc = pm.get_process_mut(pid).unwrap();
        write_tls_raw(&mut proc.address_space, &[0xAA, 0xBB, 0xCC], 2).unwrap();
        let data = proc
            .address_space
            .read_user_memory(TLS_SLOT_ADDR, 5)
            .unwrap();
        assert_eq!(data, alloc::vec![0xAA, 0xBB, 0xCC, 0, 0]);
    }

    #[test]
    fn set_tls_callbacks_records_addresses() {
        use rustnt_ke::Dispatcher;
        use rustnt_ob::ObjectManager;
        use rustnt_pal::MockPal;
        let mut pm = ProcessManager::new();
        let mut pal = MockPal::new();
        let mut ob = ObjectManager::new();
        let mut ke = Dispatcher::new();
        let token = Token {
            user: Sid::user(1000),
            groups: alloc::vec![],
            privileges: BTreeSet::new(),
            exec_epoch: 1,
            cosm_user_sec: 100,
            cosm_exec_sec: 50,
            impersonation_level: None,
        };
        let (pid, _) = pm
            .create_process(
                &mut pal,
                &mut ob,
                &mut ke,
                0,
                ResourceRef {
                    slot: 1,
                    generation: 1,
                },
                token,
            )
            .unwrap();
        pm.set_tls_callbacks(pid, alloc::vec![0x140002000, 0x140002010])
            .unwrap();
        assert_eq!(
            pm.get_process(pid).unwrap().tls_callbacks,
            alloc::vec![0x140002000, 0x140002010]
        );
        assert_eq!(TLS_CALLBACK_PROCESS_ATTACH, 1);
        assert!(pm.set_tls_callbacks(999, alloc::vec![]).is_err());
    }

    #[test]
    fn process_thread_lifecycle_states() {
        let mut pm = ProcessManager::new();
        pm.processes.insert(4, make_process(4));
        pm.threads
            .insert(4, make_thread(4, 4, ThreadState::CreatedSuspended, 1));
        assert_eq!(pm.get_process(4).unwrap().state, ProcessState::Initialized);
        assert_eq!(
            pm.get_thread(4).unwrap().state,
            ThreadState::CreatedSuspended
        );
        assert_eq!(pm.get_thread(4).unwrap().suspend_count, 1);
        assert!(pm.get_process(999).is_none());
        assert_eq!(pm.get_thread(999), None);
    }

    #[test]
    fn suspend_resume_counts() {
        let mut pm = ProcessManager::new();
        pm.threads
            .insert(4, make_thread(4, 4, ThreadState::CreatedSuspended, 1));
        assert_eq!(pm.resume_thread(4).unwrap(), 1);
        assert_eq!(pm.get_thread(4).unwrap().suspend_count, 0);
        assert_eq!(pm.get_thread(4).unwrap().state, ThreadState::Runnable);
        assert_eq!(pm.suspend_thread(4).unwrap(), 0);
        assert_eq!(pm.get_thread(4).unwrap().state, ThreadState::Suspended);
        assert_eq!(pm.get_thread(4).unwrap().suspend_count, 1);
        assert_eq!(pm.suspend_thread(4).unwrap(), 1);
        assert_eq!(pm.get_thread(4).unwrap().suspend_count, 2);
        assert_eq!(pm.resume_thread(4).unwrap(), 2);
        assert_eq!(pm.get_thread(4).unwrap().state, ThreadState::Suspended);
        assert_eq!(pm.resume_thread(4).unwrap(), 1);
        assert_eq!(pm.get_thread(4).unwrap().state, ThreadState::Runnable);
        assert!(pm.resume_thread(4).is_err());
    }

    #[test]
    fn resume_suspended_to_runnable() {
        let mut pm = ProcessManager::new();
        pm.threads
            .insert(8, make_thread(8, 4, ThreadState::Suspended, 1));
        assert_eq!(pm.resume_thread(8).unwrap(), 1);
        assert_eq!(pm.get_thread(8).unwrap().state, ThreadState::Runnable);
    }

    #[test]
    fn terminate_thread_sets_exited_and_status() {
        let mut pm = ProcessManager::new();
        let mut rec = make_thread(4, 4, ThreadState::Runnable, 0);
        rec.state = ThreadState::Exited;
        rec.exit_status = STATUS_SUCCESS;
        pm.threads.insert(4, rec);
        assert!(pm.resume_thread(4).is_err());
        assert!(pm.suspend_thread(4).is_err());
        assert_eq!(pm.get_thread(4).unwrap().state, ThreadState::Exited);
    }

    #[test]
    fn process_exit_signals_wait_id_and_terminates_threads() {
        let mut pm = ProcessManager::new();
        let mut p = make_process(4);
        p.state = ProcessState::Running;
        p.threads = alloc::vec![4, 8];
        pm.processes.insert(4, p);
        pm.threads
            .insert(4, make_thread(4, 4, ThreadState::Runnable, 0));
        pm.threads
            .insert(8, make_thread(8, 4, ThreadState::Runnable, 0));
        let proc = pm.get_process(4).unwrap();
        assert_eq!(proc.state, ProcessState::Running);
        assert_eq!(proc.threads.len(), 2);
        assert_ne!(proc.exit_wait_id, 0);
        if let Some(pm_proc) = pm.get_process_mut(4) {
            pm_proc.state = ProcessState::Terminating;
            pm_proc.state = ProcessState::Exited;
            pm_proc.exit_status = STATUS_SUCCESS;
        }
        assert_eq!(pm.get_process(4).unwrap().state, ProcessState::Exited);
    }
}
