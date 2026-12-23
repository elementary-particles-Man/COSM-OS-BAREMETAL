#![no_std]
extern crate alloc;

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

use rustnt_abi::{
    NtStatus, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER, STATUS_PENDING,
    STATUS_SEMAPHORE_LIMIT_EXCEEDED, STATUS_SUCCESS, STATUS_TIMEOUT, STATUS_USER_APC,
};
use rustnt_pal::{Pal, ResourceRef};

pub type WaitObjId = u64;
pub type ThreadId = u64;

pub mod lifecycle;
pub use lifecycle::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatcherObject {
    Event {
        manual_reset: bool,
        signaled: bool,
    },
    Semaphore {
        count: i32,
        max_count: i32,
    },
    Mutant {
        owner: Option<ThreadId>,
        recursion: u32,
        abandoned: bool,
    },
    Timer {
        deadline_ns: Option<u64>,
        period_ns: u64,
        signaled: bool,
    },
    ExitObject {
        signaled: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitType {
    WaitAll,
    WaitAny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApcEntry {
    pub routine: u64,
    pub arg1: u64,
    pub arg2: u64,
    pub user_mode: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitRecord {
    pub task: ResourceRef,
    pub thread_id: ThreadId,
    pub wait_seq: u64,
    pub objects: Vec<WaitObjId>,
    pub wait_type: WaitType,
    pub alertable: bool,
    pub completed: Option<NtStatus>,
}

#[derive(Debug)]
pub struct Dispatcher {
    next_id: WaitObjId,
    next_wait_seq: u64,
    objects: BTreeMap<WaitObjId, DispatcherObject>,
    apcs: BTreeMap<ThreadId, VecDeque<ApcEntry>>,
    waits: Vec<WaitRecord>,
}

impl Default for Dispatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Dispatcher {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            next_wait_seq: 1,
            objects: BTreeMap::new(),
            apcs: BTreeMap::new(),
            waits: Vec::new(),
        }
    }

    fn alloc_id(&mut self) -> WaitObjId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn create_event(&mut self, manual_reset: bool, initial_state: bool) -> WaitObjId {
        let id = self.alloc_id();
        self.objects.insert(
            id,
            DispatcherObject::Event {
                manual_reset,
                signaled: initial_state,
            },
        );
        id
    }

    pub fn create_semaphore(
        &mut self,
        initial_count: i32,
        max_count: i32,
    ) -> Result<WaitObjId, NtStatus> {
        if max_count <= 0 || initial_count < 0 || initial_count > max_count {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let id = self.alloc_id();
        self.objects.insert(
            id,
            DispatcherObject::Semaphore {
                count: initial_count,
                max_count,
            },
        );
        Ok(id)
    }

    pub fn create_mutant(&mut self, owner: Option<ThreadId>) -> WaitObjId {
        let id = self.alloc_id();
        self.objects.insert(
            id,
            DispatcherObject::Mutant {
                owner,
                recursion: if owner.is_some() { 1 } else { 0 },
                abandoned: false,
            },
        );
        id
    }

    pub fn create_timer(&mut self, deadline_ns: Option<u64>, period_ns: u64) -> WaitObjId {
        let id = self.alloc_id();
        self.objects.insert(
            id,
            DispatcherObject::Timer {
                deadline_ns,
                period_ns,
                signaled: false,
            },
        );
        id
    }

    pub fn create_exit_object(&mut self, signaled: bool) -> WaitObjId {
        let id = self.alloc_id();
        self.objects
            .insert(id, DispatcherObject::ExitObject { signaled });
        id
    }

    fn wake_waiters_for(&mut self, pal: &mut dyn Pal, id: WaitObjId) {
        let mut to_wake: Vec<(ResourceRef, u64)> = Vec::new();
        for w in &self.waits {
            if w.completed.is_none() && w.objects.contains(&id) && self.is_satisfied(w) {
                to_wake.push((w.task, w.wait_seq));
            }
        }
        for (task, seq) in to_wake {
            let _ = pal.wait_wake(task, seq, STATUS_SUCCESS);
        }
    }

    pub fn set_event(&mut self, pal: &mut dyn Pal, id: WaitObjId) -> Result<(), NtStatus> {
        match self.objects.get_mut(&id) {
            Some(DispatcherObject::Event { signaled, .. }) => {
                *signaled = true;
                self.wake_waiters_for(pal, id);
                Ok(())
            }
            Some(_) => Err(STATUS_INVALID_HANDLE),
            None => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn reset_event(&mut self, id: WaitObjId) -> Result<(), NtStatus> {
        match self.objects.get_mut(&id) {
            Some(DispatcherObject::Event { signaled, .. }) => {
                *signaled = false;
                Ok(())
            }
            _ => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn release_semaphore(
        &mut self,
        pal: &mut dyn Pal,
        id: WaitObjId,
        release_count: i32,
    ) -> Result<i32, NtStatus> {
        if release_count <= 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        match self.objects.get_mut(&id) {
            Some(DispatcherObject::Semaphore { count, max_count }) => {
                if *count + release_count > *max_count {
                    return Err(STATUS_SEMAPHORE_LIMIT_EXCEEDED);
                }
                *count += release_count;
                let new_count = *count;
                self.wake_waiters_for(pal, id);
                Ok(new_count)
            }
            _ => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn release_mutant(
        &mut self,
        pal: &mut dyn Pal,
        id: WaitObjId,
        thread_id: ThreadId,
    ) -> Result<i32, NtStatus> {
        match self.objects.get_mut(&id) {
            Some(DispatcherObject::Mutant {
                owner, recursion, ..
            }) => {
                if *owner != Some(thread_id) {
                    return Err(STATUS_INVALID_HANDLE);
                }
                if *recursion > 1 {
                    *recursion -= 1;
                    Ok(*recursion as i32)
                } else {
                    *recursion = 0;
                    *owner = None;
                    self.wake_waiters_for(pal, id);
                    Ok(0)
                }
            }
            _ => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn abandon_mutants_for_thread(&mut self, pal: &mut dyn Pal, thread_id: ThreadId) {
        let mut ids: Vec<WaitObjId> = Vec::new();
        for (id, obj) in self.objects.iter_mut() {
            if let DispatcherObject::Mutant {
                owner,
                recursion,
                abandoned,
            } = obj
            {
                if *owner == Some(thread_id) {
                    *owner = None;
                    *recursion = 0;
                    *abandoned = true;
                    ids.push(*id);
                }
            }
        }
        for id in ids {
            self.wake_waiters_for(pal, id);
        }
    }

    pub fn signal_exit(&mut self, pal: &mut dyn Pal, id: WaitObjId) -> Result<(), NtStatus> {
        match self.objects.get_mut(&id) {
            Some(DispatcherObject::ExitObject { signaled }) => {
                *signaled = true;
                self.wake_waiters_for(pal, id);
                Ok(())
            }
            _ => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn queue_apc(&mut self, pal: &mut dyn Pal, thread_id: ThreadId, apc: ApcEntry) {
        self.apcs.entry(thread_id).or_default().push_back(apc);
        // Wake via PAL wait_wake using thread_id encoded as task slot.
        // No pending wait_seq exists for APC wake; use 0 / STATUS_USER_APC.
        let _ = pal.wait_wake(
            ResourceRef {
                slot: thread_id,
                generation: 0,
            },
            0,
            STATUS_USER_APC,
        );
    }

    pub fn dequeue_apc(&mut self, thread_id: ThreadId) -> Option<ApcEntry> {
        self.apcs.get_mut(&thread_id).and_then(|q| q.pop_front())
    }

    pub fn is_signaled(&self, id: WaitObjId, thread_id: ThreadId) -> bool {
        match self.objects.get(&id) {
            Some(DispatcherObject::Event { signaled, .. }) => *signaled,
            Some(DispatcherObject::Semaphore { count, .. }) => *count > 0,
            Some(DispatcherObject::Mutant { owner, .. }) => {
                owner.is_none() || *owner == Some(thread_id)
            }
            Some(DispatcherObject::Timer { signaled, .. }) => *signaled,
            Some(DispatcherObject::ExitObject { signaled }) => *signaled,
            None => false,
        }
    }

    fn is_satisfied(&self, w: &WaitRecord) -> bool {
        match w.wait_type {
            WaitType::WaitAll => {
                !w.objects.is_empty()
                    && w.objects
                        .iter()
                        .all(|id| self.is_signaled(*id, w.thread_id))
            }
            WaitType::WaitAny => w
                .objects
                .iter()
                .any(|id| self.is_signaled(*id, w.thread_id)),
        }
    }

    fn consume(&mut self, w: &WaitRecord) -> NtStatus {
        match w.wait_type {
            WaitType::WaitAll => {
                for id in &w.objects {
                    self.consume_one(*id, w.thread_id);
                }
                STATUS_SUCCESS
            }
            WaitType::WaitAny => {
                for id in &w.objects {
                    if self.is_signaled(*id, w.thread_id) {
                        self.consume_one(*id, w.thread_id);
                        return STATUS_SUCCESS;
                    }
                }
                STATUS_PENDING
            }
        }
    }

    fn consume_one(&mut self, id: WaitObjId, thread_id: ThreadId) {
        match self.objects.get_mut(&id) {
            Some(DispatcherObject::Event {
                manual_reset,
                signaled,
            }) => {
                if !*manual_reset {
                    *signaled = false;
                }
            }
            Some(DispatcherObject::Semaphore { count, .. }) => {
                if *count > 0 {
                    *count -= 1;
                }
            }
            Some(DispatcherObject::Mutant {
                owner,
                recursion,
                abandoned,
            }) => {
                if *abandoned {
                    *abandoned = false;
                }
                if owner.is_none() {
                    *owner = Some(thread_id);
                    *recursion = 1;
                } else if *owner == Some(thread_id) {
                    *recursion += 1;
                }
            }
            Some(DispatcherObject::Timer { signaled, .. }) => {
                *signaled = false;
            }
            Some(DispatcherObject::ExitObject { .. }) => {}
            None => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn wait(
        &mut self,
        pal: &mut dyn Pal,
        task: ResourceRef,
        thread_id: ThreadId,
        objects: Vec<WaitObjId>,
        wait_type: WaitType,
        alertable: bool,
        deadline_ns: Option<u64>,
    ) -> Result<NtStatus, NtStatus> {
        if objects.is_empty() {
            return Err(STATUS_INVALID_PARAMETER);
        }
        for id in &objects {
            if !self.objects.contains_key(id) {
                return Err(STATUS_INVALID_HANDLE);
            }
        }

        let probe = WaitRecord {
            task,
            thread_id,
            wait_seq: self.next_wait_seq,
            objects: objects.clone(),
            wait_type,
            alertable,
            completed: None,
        };
        if self.is_satisfied(&probe) {
            let status = self.consume(&probe);
            return Ok(status);
        }

        let seq = self.next_wait_seq;
        self.next_wait_seq += 1;
        let record = WaitRecord {
            task,
            thread_id,
            wait_seq: seq,
            objects,
            wait_type,
            alertable,
            completed: None,
        };
        self.waits.push(record);

        let _ = pal.wait_arm(task, seq, deadline_ns);

        let idx = self.waits.iter().position(|w| w.wait_seq == seq);
        if let Some(i) = idx {
            if self.is_satisfied(&self.waits[i]) {
                let w = self.waits[i].clone();
                let status = self.consume(&w);
                self.waits[i].completed = Some(status);
                return Ok(status);
            }
        }
        Ok(STATUS_PENDING)
    }

    pub fn cancel_wait_timeout(&mut self, task: ResourceRef, wait_seq: u64) -> Option<NtStatus> {
        if let Some(pos) = self
            .waits
            .iter()
            .position(|w| w.task == task && w.wait_seq == wait_seq)
        {
            let w = self.waits.remove(pos);
            Some(w.completed.unwrap_or(STATUS_TIMEOUT))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use rustnt_pal::{
        AuditEventKind, Completion, ObjectCheckResult, ObjectOpenMode, RequestKey,
        StoreCommitResult, SubjectRef, UserRange, VmProtection,
    };

    struct MockPal {
        woken: Vec<ThreadId>,
        armed: Vec<ThreadId>,
    }
    impl MockPal {
        fn new() -> Self {
            Self {
                woken: Vec::new(),
                armed: Vec::new(),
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
            task: ResourceRef,
            _wait_seq: u64,
            _deadline_ns: Option<u64>,
        ) -> Result<(), NtStatus> {
            self.armed.push(task.slot);
            Ok(())
        }
        fn wait_wake(
            &mut self,
            task: ResourceRef,
            _wait_seq: u64,
            _status: NtStatus,
        ) -> Result<bool, NtStatus> {
            self.woken.push(task.slot);
            Ok(true)
        }
        fn object_open(
            &mut self,
            _namespace_hash: u64,
            _subject: SubjectRef,
            _mode: ObjectOpenMode,
        ) -> Result<ResourceRef, ObjectCheckResult> {
            Ok(ResourceRef {
                slot: 3,
                generation: 1,
            })
        }
        fn object_check(
            &self,
            _namespace_hash: u64,
            _subject: SubjectRef,
            _mode: ObjectOpenMode,
        ) -> ObjectCheckResult {
            ObjectCheckResult::Allowed
        }
        fn io_submit(
            &mut self,
            _key: RequestKey,
            _target: ResourceRef,
            _offset: u64,
            _len: u64,
            _is_write: bool,
        ) -> Result<(), NtStatus> {
            Ok(())
        }
        fn io_cancel(&mut self, _key: RequestKey) -> Result<bool, NtStatus> {
            Ok(true)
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
            Ok(0)
        }
        fn current_authority_epoch(&self) -> u64 {
            0
        }
    }

    fn dummy_task() -> ResourceRef {
        ResourceRef {
            slot: 0,
            generation: 0,
        }
    }

    #[test]
    fn i4_waitall_partial_no_consumption() {
        let mut d = Dispatcher::new();
        let mut pal = MockPal::new();
        let e1 = d.create_event(false, true);
        let e2 = d.create_event(false, false);
        let sem = d.create_semaphore(1, 1).unwrap();
        let st = d
            .wait(
                &mut pal,
                dummy_task(),
                1,
                alloc::vec![e1, e2, sem],
                WaitType::WaitAll,
                false,
                None,
            )
            .unwrap();
        assert_eq!(st, STATUS_PENDING);
        assert!(d.is_signaled(e1, 1));
        assert!(d.is_signaled(sem, 1));
        d.set_event(&mut pal, e2).unwrap();
        let st2 = d
            .wait(
                &mut pal,
                dummy_task(),
                1,
                alloc::vec![e1, e2, sem],
                WaitType::WaitAll,
                false,
                None,
            )
            .unwrap();
        assert_eq!(st2, STATUS_SUCCESS);
        assert!(!d.is_signaled(e1, 1));
        assert!(!d.is_signaled(e2, 1));
        assert!(!d.is_signaled(sem, 1));
    }

    #[test]
    fn t08_wake_before_park() {
        let mut d = Dispatcher::new();
        let mut pal = MockPal::new();
        let e = d.create_event(false, true);
        let st = d
            .wait(
                &mut pal,
                dummy_task(),
                7,
                alloc::vec![e],
                WaitType::WaitAny,
                false,
                None,
            )
            .unwrap();
        assert_eq!(st, STATUS_SUCCESS);
        assert!(pal.armed.is_empty());
    }

    #[test]
    fn t09_mutant_abandonment() {
        let mut d = Dispatcher::new();
        let mut pal = MockPal::new();
        let m = d.create_mutant(Some(42));
        d.abandon_mutants_for_thread(&mut pal, 42);
        assert!(d.is_signaled(m, 99));
        let st = d
            .wait(
                &mut pal,
                dummy_task(),
                99,
                alloc::vec![m],
                WaitType::WaitAny,
                false,
                None,
            )
            .unwrap();
        assert_eq!(st, STATUS_SUCCESS);
        assert!(!d.is_signaled(m, 42));
        assert_eq!(d.release_mutant(&mut pal, m, 99).unwrap(), 0);
    }

    #[test]
    fn apc_wakeup() {
        let mut d = Dispatcher::new();
        let mut pal = MockPal::new();
        let apc = ApcEntry {
            routine: 0x1000,
            arg1: 1,
            arg2: 2,
            user_mode: true,
        };
        d.queue_apc(&mut pal, 5, apc);
        assert!(pal.woken.contains(&5));
        assert_eq!(d.dequeue_apc(5), Some(apc));
        assert_eq!(d.dequeue_apc(5), None);
    }

    #[test]
    fn waitany_order_and_semaphore() {
        let mut d = Dispatcher::new();
        let mut pal = MockPal::new();
        let e1 = d.create_event(false, false);
        let e2 = d.create_event(false, true);
        let st = d
            .wait(
                &mut pal,
                dummy_task(),
                1,
                alloc::vec![e1, e2],
                WaitType::WaitAny,
                false,
                None,
            )
            .unwrap();
        assert_eq!(st, STATUS_SUCCESS);
        assert!(!d.is_signaled(e2, 1));
        assert!(!d.is_signaled(e1, 1));
    }
}
