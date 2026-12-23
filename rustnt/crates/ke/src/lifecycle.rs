use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use super::{ThreadId, WaitObjId};
use rustnt_abi::{
    NtStatus, STATUS_ABANDONED_WAIT_0, STATUS_CANCELLED, STATUS_INVALID_HANDLE, STATUS_TIMEOUT,
    STATUS_WAIT_0,
};
use rustnt_pal::{Pal, ResourceRef};

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WaitRecordId {
    pub slot: u32,
    pub generation: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WaitRecordState {
    Armed,
    Signaled,
    TimedOut,
    Cancelled,
    Abandoned,
    ThreadTerminated,
    ObjectDestroyed,
}

impl WaitRecordState {
    pub const fn is_terminal(self) -> bool {
        !matches!(self, Self::Armed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedWaitRecord {
    pub id: WaitRecordId,
    pub task: ResourceRef,
    pub thread_id: ThreadId,
    pub wait_seq: u64,
    pub objects: Vec<WaitObjId>,
    pub deadline_ns: Option<u64>,
    pub state: WaitRecordState,
    pub final_status: Option<NtStatus>,
}

#[derive(Default)]
pub struct WaitTable {
    records: BTreeMap<u32, (u32, ManagedWaitRecord)>,
    free_slots: Vec<u32>,
    next_slot: u32,
    next_seq: u64,
    next_generation: BTreeMap<u32, u32>,
}

impl WaitTable {
    pub fn new() -> Self {
        Self {
            records: BTreeMap::new(),
            free_slots: Vec::new(),
            next_slot: 0,
            next_seq: 0,
            next_generation: BTreeMap::new(),
        }
    }

    pub fn arm(
        &mut self,
        pal: &mut dyn Pal,
        task: ResourceRef,
        thread_id: ThreadId,
        objects: Vec<WaitObjId>,
        deadline_ns: Option<u64>,
    ) -> Result<WaitRecordId, NtStatus> {
        let slot = match self.free_slots.pop() {
            Some(s) => s,
            None => {
                let s = self.next_slot;
                self.next_slot = self.next_slot.wrapping_add(1);
                s
            }
        };
        let generation = self.next_generation.get(&slot).copied().unwrap_or(1);
        let wait_seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);

        if let Err(status) = pal.wait_arm(task, wait_seq, deadline_ns) {
            self.free_slots.push(slot);
            return Err(status);
        }

        let id = WaitRecordId { slot, generation };
        let record = ManagedWaitRecord {
            id,
            task,
            thread_id,
            wait_seq,
            objects,
            deadline_ns,
            state: WaitRecordState::Armed,
            final_status: None,
        };
        self.records.insert(slot, (generation, record));
        Ok(id)
    }

    fn try_complete(
        &mut self,
        pal: &mut dyn Pal,
        id: WaitRecordId,
        new_state: WaitRecordState,
        status: NtStatus,
    ) -> bool {
        let entry = match self.records.get_mut(&id.slot) {
            Some(e) => e,
            None => return false,
        };
        if entry.0 != id.generation {
            return false;
        }
        if entry.1.state != WaitRecordState::Armed {
            return false;
        }
        entry.1.state = new_state;
        entry.1.final_status = Some(status);
        let task = entry.1.task;
        let wait_seq = entry.1.wait_seq;
        let _ = pal.wait_wake(task, wait_seq, status);
        true
    }

    pub fn signal(&mut self, pal: &mut dyn Pal, id: WaitRecordId, index: u32) -> bool {
        let status = STATUS_WAIT_0 + index as i32;
        self.try_complete(pal, id, WaitRecordState::Signaled, status)
    }

    pub fn abandon(&mut self, pal: &mut dyn Pal, id: WaitRecordId, index: u32) -> bool {
        let status = STATUS_ABANDONED_WAIT_0 + index as i32;
        self.try_complete(pal, id, WaitRecordState::Abandoned, status)
    }

    pub fn cancel(&mut self, pal: &mut dyn Pal, id: WaitRecordId) -> bool {
        self.try_complete(pal, id, WaitRecordState::Cancelled, STATUS_CANCELLED)
    }

    pub fn expire_timers(&mut self, pal: &mut dyn Pal, now_ns: u64) -> usize {
        let ids: Vec<WaitRecordId> = self
            .records
            .values()
            .filter(|(_, r)| {
                r.state == WaitRecordState::Armed && matches!(r.deadline_ns, Some(d) if d <= now_ns)
            })
            .map(|(_, r)| r.id)
            .collect();
        let mut count = 0;
        for id in ids {
            if self.try_complete(pal, id, WaitRecordState::TimedOut, STATUS_TIMEOUT) {
                count += 1;
            }
        }
        count
    }

    pub fn terminate_thread(&mut self, pal: &mut dyn Pal, thread_id: ThreadId) -> usize {
        let ids: Vec<WaitRecordId> = self
            .records
            .values()
            .filter(|(_, r)| r.state == WaitRecordState::Armed && r.thread_id == thread_id)
            .map(|(_, r)| r.id)
            .collect();
        let mut count = 0;
        for id in ids {
            if self.try_complete(pal, id, WaitRecordState::ThreadTerminated, STATUS_CANCELLED) {
                count += 1;
            }
        }
        count
    }

    pub fn destroy_object(&mut self, pal: &mut dyn Pal, obj_id: WaitObjId) -> usize {
        let ids: Vec<WaitRecordId> = self
            .records
            .values()
            .filter(|(_, r)| r.state == WaitRecordState::Armed && r.objects.contains(&obj_id))
            .map(|(_, r)| r.id)
            .collect();
        let mut count = 0;
        for id in ids {
            if self.try_complete(
                pal,
                id,
                WaitRecordState::ObjectDestroyed,
                STATUS_INVALID_HANDLE,
            ) {
                count += 1;
            }
        }
        count
    }

    pub fn retire(&mut self, id: WaitRecordId) -> bool {
        let entry = match self.records.get(&id.slot) {
            Some(e) => e,
            None => return false,
        };
        if entry.0 != id.generation {
            return false;
        }
        if entry.1.state == WaitRecordState::Armed {
            return false;
        }
        self.records.remove(&id.slot);
        let next_gen = id.generation.wrapping_add(1);
        let next_gen = if next_gen == 0 { 1 } else { next_gen };
        self.next_generation.insert(id.slot, next_gen);
        self.free_slots.push(id.slot);
        true
    }

    pub fn get(&self, id: WaitRecordId) -> Option<&ManagedWaitRecord> {
        let entry = self.records.get(&id.slot)?;
        if entry.0 != id.generation {
            return None;
        }
        Some(&entry.1)
    }

    pub fn active_count(&self) -> usize {
        self.records
            .values()
            .filter(|(_, r)| r.state == WaitRecordState::Armed)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_pal::MockPal;

    fn task() -> ResourceRef {
        ResourceRef {
            slot: 1,
            generation: 1,
        }
    }

    #[test]
    fn unique_terminal_signal_vs_cancel_vs_timeout() {
        let mut pal = MockPal::new();
        let mut table = WaitTable::new();
        let id = table
            .arm(&mut pal, task(), 1, alloc::vec![1], Some(100))
            .unwrap();
        assert!(table.signal(&mut pal, id, 0));
        assert!(!table.cancel(&mut pal, id));
        assert!(!table.signal(&mut pal, id, 0));
        assert_eq!(table.expire_timers(&mut pal, 200), 0);
        let rec = table.get(id).unwrap();
        assert_eq!(rec.state, WaitRecordState::Signaled);
        assert_eq!(rec.final_status, Some(STATUS_WAIT_0));
        assert_eq!(table.active_count(), 0);
    }

    #[test]
    fn aba_prevention_on_reused_slot() {
        let mut pal = MockPal::new();
        let mut table = WaitTable::new();
        let id1 = table
            .arm(&mut pal, task(), 1, alloc::vec![1], None)
            .unwrap();
        assert!(table.signal(&mut pal, id1, 0));
        assert!(table.retire(id1));
        let id2 = table
            .arm(&mut pal, task(), 1, alloc::vec![1], None)
            .unwrap();
        assert_eq!(id1.slot, id2.slot);
        assert_ne!(id1.generation, id2.generation);
        assert!(table.get(id1).is_none());
        assert!(table.get(id2).is_some());
        assert!(!table.cancel(&mut pal, id1));
        assert!(table.cancel(&mut pal, id2));
    }

    #[test]
    fn late_notification_on_terminal_rejected() {
        let mut pal = MockPal::new();
        let mut table = WaitTable::new();
        let id = table
            .arm(&mut pal, task(), 1, alloc::vec![1], None)
            .unwrap();
        assert!(table.cancel(&mut pal, id));
        assert!(!table.signal(&mut pal, id, 0));
        assert!(!table.abandon(&mut pal, id, 0));
        assert!(!table.cancel(&mut pal, id));
        assert_eq!(table.get(id).unwrap().state, WaitRecordState::Cancelled);
    }

    #[test]
    fn timer_expire_uses_pal_time_and_races_cancel() {
        let mut pal = MockPal::new();
        let mut table = WaitTable::new();
        let id1 = table
            .arm(&mut pal, task(), 1, alloc::vec![1], Some(100))
            .unwrap();
        let id2 = table
            .arm(&mut pal, task(), 1, alloc::vec![1], Some(200))
            .unwrap();
        assert_eq!(table.expire_timers(&mut pal, 50), 0);
        assert!(table.cancel(&mut pal, id1));
        assert_eq!(table.expire_timers(&mut pal, 100), 0);
        assert_eq!(table.expire_timers(&mut pal, 200), 1);
        assert_eq!(table.get(id2).unwrap().state, WaitRecordState::TimedOut);
        assert_eq!(table.get(id2).unwrap().final_status, Some(STATUS_TIMEOUT));
    }

    #[test]
    fn terminate_thread_and_destroy_object_cleanup() {
        let mut pal = MockPal::new();
        let mut table = WaitTable::new();
        let id1 = table
            .arm(&mut pal, task(), 1, alloc::vec![1], None)
            .unwrap();
        let id2 = table
            .arm(&mut pal, task(), 2, alloc::vec![2], None)
            .unwrap();
        let id3 = table
            .arm(&mut pal, task(), 1, alloc::vec![2], None)
            .unwrap();
        assert_eq!(table.destroy_object(&mut pal, 2), 2);
        assert_eq!(
            table.get(id2).unwrap().state,
            WaitRecordState::ObjectDestroyed
        );
        assert_eq!(
            table.get(id3).unwrap().state,
            WaitRecordState::ObjectDestroyed
        );
        assert_eq!(table.terminate_thread(&mut pal, 1), 1);
        assert_eq!(
            table.get(id1).unwrap().state,
            WaitRecordState::ThreadTerminated
        );
        assert_eq!(table.active_count(), 0);
    }

    #[test]
    fn retire_refuses_armed_record() {
        let mut pal = MockPal::new();
        let mut table = WaitTable::new();
        let id = table
            .arm(&mut pal, task(), 1, alloc::vec![1], None)
            .unwrap();
        assert!(!table.retire(id));
        assert!(table.get(id).is_some());
        assert!(table.cancel(&mut pal, id));
        assert!(table.retire(id));
        assert!(table.get(id).is_none());
    }
}
