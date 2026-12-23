#![no_std]
extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use rustnt_abi::{
    Handle, NtStatus, STATUS_ACCESS_DENIED, STATUS_INVALID_HANDLE, STATUS_INVALID_PARAMETER,
    STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND,
};

pub mod namespace;
pub use namespace::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    Process,
    Thread,
    Event,
    Semaphore,
    Mutant,
    Timer,
    File,
    Section,
    Key,
    Port,
    Directory,
    IoCompletion,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ObjectLifecycle {
    Constructing,
    Live,
    Closing,
    Dead,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NtObjectId {
    pub slot: u32,
    pub generation: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HandleEntry {
    pub object: NtObjectId,
    pub granted: u32,
    pub flags: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectHeader {
    pub kind: ObjectKind,
    pub refs: u64,
    pub handles: u64,
    pub lifecycle: ObjectLifecycle,
    pub data_id: Option<u64>,
    pub name: Option<String>,
    pub authority_epoch: u64,
}

pub struct ObjectManager {
    objects: BTreeMap<NtObjectId, ObjectHeader>,
    by_name: BTreeMap<String, NtObjectId>,
    next_slot: u32,
    next_generation: u32,
    free_slots: Vec<(u32, u32)>,
}

impl Default for ObjectManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectManager {
    pub fn new() -> Self {
        Self {
            objects: BTreeMap::new(),
            by_name: BTreeMap::new(),
            next_slot: 0,
            next_generation: 1,
            free_slots: Vec::new(),
        }
    }

    pub fn create_object(
        &mut self,
        kind: ObjectKind,
        name: Option<String>,
        data_id: Option<u64>,
        authority_epoch: u64,
    ) -> Result<NtObjectId, NtStatus> {
        if let Some(ref n) = name {
            if self.by_name.contains_key(n) {
                return Err(STATUS_OBJECT_NAME_COLLISION);
            }
        }
        let (slot, generation) = if let Some((s, g)) = self.free_slots.pop() {
            (s, g)
        } else {
            let s = self.next_slot;
            self.next_slot = self.next_slot.wrapping_add(1);
            let g = self.next_generation;
            self.next_generation = self.next_generation.wrapping_add(1);
            (s, g)
        };
        let id = NtObjectId { slot, generation };
        let header = ObjectHeader {
            kind,
            refs: 1,
            handles: 0,
            lifecycle: ObjectLifecycle::Live,
            data_id,
            name: name.clone(),
            authority_epoch,
        };
        if let Some(ref n) = name {
            self.by_name.insert(n.clone(), id);
        }
        self.objects.insert(id, header);
        Ok(id)
    }

    pub fn lookup_name(
        &self,
        name: &str,
        expected_kind: Option<ObjectKind>,
    ) -> Result<NtObjectId, NtStatus> {
        let id = self
            .by_name
            .get(name)
            .copied()
            .ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        let header = self.objects.get(&id).ok_or(STATUS_OBJECT_NAME_NOT_FOUND)?;
        if header.lifecycle == ObjectLifecycle::Dead {
            return Err(STATUS_OBJECT_NAME_NOT_FOUND);
        }
        if let Some(k) = expected_kind {
            if header.kind != k {
                return Err(STATUS_INVALID_PARAMETER);
            }
        }
        Ok(id)
    }

    pub fn get(&self, id: NtObjectId) -> Option<&ObjectHeader> {
        self.objects.get(&id)
    }

    pub fn add_ref(&mut self, id: NtObjectId) -> Result<u64, NtStatus> {
        let header = self.objects.get_mut(&id).ok_or(STATUS_INVALID_HANDLE)?;
        if header.lifecycle == ObjectLifecycle::Dead {
            return Err(STATUS_INVALID_HANDLE);
        }
        header.refs = header.refs.saturating_add(1);
        Ok(header.refs)
    }

    pub fn release_ref(&mut self, id: NtObjectId) -> Result<bool, NtStatus> {
        let header = self.objects.get_mut(&id).ok_or(STATUS_INVALID_HANDLE)?;
        if header.refs == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        header.refs -= 1;
        let refs = header.refs;
        let handles = header.handles;
        if refs == 0 && handles == 0 {
            if let Some(h) = self.objects.remove(&id) {
                if let Some(name) = h.name {
                    self.by_name.remove(&name);
                }
                self.free_slots
                    .push((id.slot, id.generation.wrapping_add(1)));
            }
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn attach_handle(&mut self, id: NtObjectId) -> Result<(), NtStatus> {
        let header = self.objects.get_mut(&id).ok_or(STATUS_INVALID_HANDLE)?;
        if header.lifecycle == ObjectLifecycle::Dead {
            return Err(STATUS_INVALID_HANDLE);
        }
        header.refs = header.refs.saturating_add(1);
        header.handles = header.handles.saturating_add(1);
        Ok(())
    }

    pub fn detach_handle(&mut self, id: NtObjectId) -> Result<bool, NtStatus> {
        let header = self.objects.get_mut(&id).ok_or(STATUS_INVALID_HANDLE)?;
        if header.handles == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        header.handles -= 1;
        if header.handles == 0 && header.lifecycle == ObjectLifecycle::Live {
            header.lifecycle = ObjectLifecycle::Closing;
        }
        self.release_ref(id)
    }

    pub fn object_count(&self) -> usize {
        self.objects.len()
    }

    pub fn is_alive(&self, id: NtObjectId) -> bool {
        matches!(
            self.objects.get(&id).map(|h| h.lifecycle),
            Some(ObjectLifecycle::Live) | Some(ObjectLifecycle::Constructing)
        )
    }
}

pub struct HandleTable {
    entries: BTreeMap<Handle, HandleEntry>,
    next_handle: u64,
}

impl Default for HandleTable {
    fn default() -> Self {
        Self::new()
    }
}

impl HandleTable {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            next_handle: 1,
        }
    }

    fn alloc_handle(&mut self) -> Handle {
        loop {
            let h = self.next_handle as Handle;
            self.next_handle = self.next_handle.wrapping_add(1);
            if !self.entries.contains_key(&h) {
                return h;
            }
        }
    }

    pub fn insert(
        &mut self,
        ob: &mut ObjectManager,
        object: NtObjectId,
        granted: u32,
        flags: u32,
    ) -> Result<Handle, NtStatus> {
        ob.attach_handle(object)?;
        let h = self.alloc_handle();
        self.entries.insert(
            h,
            HandleEntry {
                object,
                granted,
                flags,
            },
        );
        Ok(h)
    }

    pub fn lookup(&self, handle: Handle) -> Result<HandleEntry, NtStatus> {
        self.entries
            .get(&handle)
            .copied()
            .ok_or(STATUS_INVALID_HANDLE)
    }

    pub fn lookup_typed(
        &self,
        ob: &ObjectManager,
        handle: Handle,
        kind: ObjectKind,
        required_access: u32,
    ) -> Result<HandleEntry, NtStatus> {
        let entry = self.lookup(handle)?;
        let header = ob.get(entry.object).ok_or(STATUS_INVALID_HANDLE)?;
        if header.kind != kind {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if !ob.is_alive(entry.object) {
            return Err(STATUS_INVALID_HANDLE);
        }
        if entry.granted & required_access != required_access {
            return Err(STATUS_ACCESS_DENIED);
        }
        Ok(entry)
    }

    pub fn close(&mut self, ob: &mut ObjectManager, handle: Handle) -> Result<bool, NtStatus> {
        let entry = self.entries.remove(&handle).ok_or(STATUS_INVALID_HANDLE)?;
        ob.detach_handle(entry.object)
    }

    pub fn duplicate(
        &mut self,
        ob: &mut ObjectManager,
        src_handle: Handle,
        target: &mut HandleTable,
        requested_access: u32,
        flags: u32,
        close_source: bool,
    ) -> Result<Handle, NtStatus> {
        let src = self.lookup(src_handle)?;
        if src.granted & requested_access != requested_access {
            return Err(STATUS_ACCESS_DENIED);
        }
        let new_handle = target.insert(ob, src.object, requested_access, flags)?;
        if close_source {
            self.close(ob, src_handle)?;
        }
        Ok(new_handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    const READ: u32 = 0x1;
    const WRITE: u32 = 0x2;

    #[test]
    fn create_lookup_and_refs() {
        let mut om = ObjectManager::new();
        let id = om
            .create_object(
                ObjectKind::Event,
                Some(String::from("\\\\Global\\TestEvent")),
                Some(42),
                1,
            )
            .unwrap();
        assert_eq!(om.object_count(), 1);
        assert!(om.is_alive(id));
        assert_eq!(om.add_ref(id).unwrap(), 2);
        assert!(!om.release_ref(id).unwrap());
        assert_eq!(
            om.lookup_name("\\\\Global\\TestEvent", Some(ObjectKind::Event))
                .unwrap(),
            id
        );
        assert!(om
            .lookup_name("\\\\Global\\TestEvent", Some(ObjectKind::Mutant))
            .is_err());
        assert!(om.lookup_name("nope", None).is_err());
        assert!(om
            .create_object(
                ObjectKind::Event,
                Some(String::from("\\\\Global\\TestEvent")),
                None,
                1
            )
            .is_err());
    }

    #[test]
    fn handle_lifecycle() {
        let mut om = ObjectManager::new();
        let mut ht = HandleTable::new();
        let id = om
            .create_object(ObjectKind::Semaphore, None, None, 1)
            .unwrap();
        let h = ht.insert(&mut om, id, READ | WRITE, 0).unwrap();
        assert_eq!(ht.lookup(h).unwrap().object, id);
        assert_eq!(
            ht.lookup_typed(&om, h, ObjectKind::Semaphore, READ)
                .unwrap()
                .granted,
            READ | WRITE
        );
        assert!(ht.lookup_typed(&om, h, ObjectKind::Semaphore, 0x4).is_err());
        assert!(ht.lookup_typed(&om, h, ObjectKind::Event, READ).is_err());
        assert_eq!(ht.close(&mut om, h), Ok(false));
        assert_eq!(om.release_ref(id), Ok(true));
        assert_eq!(om.object_count(), 0);
        assert!(!om.is_alive(id));
    }

    #[test]
    fn duplicate_no_escalation() {
        let mut om = ObjectManager::new();
        let mut src = HandleTable::new();
        let mut dst = HandleTable::new();
        let id = om.create_object(ObjectKind::Mutant, None, None, 1).unwrap();
        let h = src.insert(&mut om, id, READ, 0).unwrap();
        assert!(src
            .duplicate(&mut om, h, &mut dst, READ | WRITE, 0, false)
            .is_err());
        let h2 = src.duplicate(&mut om, h, &mut dst, READ, 0, false).unwrap();
        assert_eq!(dst.lookup(h2).unwrap().granted, READ);
        assert_eq!(src.close(&mut om, h), Ok(false));
        assert_eq!(dst.close(&mut om, h2), Ok(false));
        assert_eq!(om.release_ref(id), Ok(true));
        assert_eq!(om.object_count(), 0);
    }

    #[test]
    fn release_ref_never_frees_with_handles() {
        let mut om = ObjectManager::new();
        let mut ht = HandleTable::new();
        let id = om.create_object(ObjectKind::Timer, None, None, 1).unwrap();
        let _h = ht.insert(&mut om, id, READ, 0).unwrap();
        assert!(!om.release_ref(id).unwrap());
        assert_eq!(om.object_count(), 1);
    }
}
