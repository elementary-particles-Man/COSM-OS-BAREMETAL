#![no_std]
extern crate alloc;

use alloc::collections::btree_map::BTreeMap;
use alloc::vec::Vec;

use rustnt_abi::{
    NtStatus, STATUS_ACCESS_DENIED, STATUS_ACCESS_VIOLATION, STATUS_CONFLICTING_ADDRESSES,
    STATUS_INVALID_PARAMETER, STATUS_MEMORY_NOT_ALLOCATED, USER_ADDR_MAX,
};
use rustnt_pal::{Pal, ResourceRef, UserRange, VmProtection};

pub const PAGE_SIZE: u64 = 4096;

pub mod section;
pub use section::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum VadState {
    Free,
    Reserved,
    Committed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BackingKind {
    Anonymous,
    File {
        data_id: u64,
        offset: u64,
        shared: bool,
    },
    Image {
        data_id: u64,
        offset: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VadEntry {
    pub base: u64,
    pub length: u64,
    pub allocation_base: u64,
    pub state: VadState,
    pub protection: VmProtection,
    pub guard: bool,
    pub cow: bool,
    pub backing: BackingKind,
    pub authority_epoch: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Anonymous,
    File,
    Image,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionObject {
    pub kind: SectionKind,
    pub size: u64,
    pub data_id: Option<u64>,
    pub authority_epoch: u64,
}

fn align_up(value: u64, alignment: u64) -> u64 {
    if alignment == 0 {
        return value;
    }
    value.saturating_add(alignment - 1) & !(alignment - 1)
}

fn contains(entry: &VadEntry, base: u64, length: u64) -> bool {
    base >= entry.base
        && base
            .checked_add(length)
            .is_some_and(|end| end <= entry.base + entry.length)
}

fn overlaps(entry: &VadEntry, base: u64, length: u64) -> bool {
    let end = base.saturating_add(length);
    base < entry.base + entry.length && end > entry.base
}

fn find_entry(vads: &BTreeMap<u64, VadEntry>, base: u64, length: u64) -> Option<(&u64, &VadEntry)> {
    vads.iter().find(|(_, e)| contains(e, base, length))
}

fn find_containing(vads: &BTreeMap<u64, VadEntry>, addr: u64) -> Option<(&u64, &VadEntry)> {
    vads.iter()
        .find(|(_, e)| addr >= e.base && addr < e.base + e.length)
}

pub struct AddressSpace {
    domain: ResourceRef,
    vads: BTreeMap<u64, VadEntry>,
    user_memory: BTreeMap<u64, u8>,
}

impl AddressSpace {
    pub fn new(domain: ResourceRef) -> Self {
        Self {
            domain,
            vads: BTreeMap::new(),
            user_memory: BTreeMap::new(),
        }
    }

    fn check_user_access(&self, addr: u64, length: u64, write: bool) -> Result<(), NtStatus> {
        if length == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let end = addr.checked_add(length).ok_or(STATUS_INVALID_PARAMETER)?;
        if addr > USER_ADDR_MAX || end > USER_ADDR_MAX {
            return Err(STATUS_ACCESS_VIOLATION);
        }
        let Some((_, entry)) = find_entry(&self.vads, addr, length) else {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        };
        if entry.state != VadState::Committed {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        }
        let readable = matches!(
            entry.protection,
            VmProtection::ReadOnly
                | VmProtection::ReadWrite
                | VmProtection::ExecuteRead
                | VmProtection::ExecuteReadWrite
        );
        let writable = matches!(
            entry.protection,
            VmProtection::ReadWrite | VmProtection::ExecuteReadWrite
        );
        if write && !writable {
            return Err(STATUS_ACCESS_DENIED);
        }
        if !write && !readable {
            return Err(STATUS_ACCESS_DENIED);
        }
        Ok(())
    }

    pub fn write_user_memory(&mut self, addr: u64, data: &[u8]) -> Result<(), NtStatus> {
        self.check_user_access(addr, data.len() as u64, true)?;
        for (i, byte) in data.iter().enumerate() {
            self.user_memory.insert(addr + i as u64, *byte);
        }
        Ok(())
    }

    pub fn read_user_memory(&self, addr: u64, length: u64) -> Result<Vec<u8>, NtStatus> {
        self.check_user_access(addr, length, false)?;
        Ok((0..length)
            .map(|offset| *self.user_memory.get(&(addr + offset)).unwrap_or(&0))
            .collect())
    }

    /// Loader-privileged image load: writes bytes into a committed range
    /// regardless of the protection bits, mirroring how an image is placed
    /// before protections are enforced. Still requires a committed VAD.
    pub fn load_image_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), NtStatus> {
        if data.is_empty() {
            return Ok(());
        }
        let Some((_, entry)) = find_entry(&self.vads, addr, data.len() as u64) else {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        };
        if entry.state != VadState::Committed {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        }
        for (i, byte) in data.iter().enumerate() {
            self.user_memory.insert(addr + i as u64, *byte);
        }
        Ok(())
    }

    pub fn read_user_u64(&self, addr: u64) -> Result<u64, NtStatus> {
        let bytes = self.read_user_memory(addr, 8)?;
        Ok(u64::from_le_bytes(bytes.try_into().unwrap()))
    }

    pub fn domain(&self) -> ResourceRef {
        self.domain
    }

    pub fn reserve(
        &mut self,
        pal: &mut dyn Pal,
        base: u64,
        length: u64,
        authority_epoch: u64,
    ) -> Result<u64, NtStatus> {
        if length == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let aligned_length = align_up(length, PAGE_SIZE);
        let range = UserRange {
            addr: base,
            len: aligned_length,
        };
        if range.validate(USER_ADDR_MAX).is_err() {
            return Err(STATUS_ACCESS_VIOLATION);
        }
        if self
            .vads
            .values()
            .any(|e| overlaps(e, base, aligned_length))
        {
            return Err(STATUS_CONFLICTING_ADDRESSES);
        }
        pal.vm_reserve(self.domain, range)?;
        let entry = VadEntry {
            base,
            length: aligned_length,
            allocation_base: base,
            state: VadState::Reserved,
            protection: VmProtection::None,
            guard: false,
            cow: false,
            backing: BackingKind::Anonymous,
            authority_epoch,
        };
        self.vads.insert(base, entry);
        Ok(base)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_inner(
        &mut self,
        pal: &mut dyn Pal,
        base: u64,
        length: u64,
        prot: VmProtection,
        backing: BackingKind,
        authority_epoch: u64,
        cow: bool,
    ) -> Result<(), NtStatus> {
        if length == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let aligned_length = align_up(length, PAGE_SIZE);
        let (key, existing) = match find_entry(&self.vads, base, aligned_length) {
            Some(v) => v,
            None => return Err(STATUS_MEMORY_NOT_ALLOCATED),
        };
        if existing.state == VadState::Free {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        }
        let allocation_base = existing.allocation_base;
        let orig_base = *key;
        let orig_length = existing.length;
        let orig_epoch = existing.authority_epoch;
        let orig_backing = existing.backing;
        let orig_protection = existing.protection;
        let orig_guard = existing.guard;
        let orig_cow = existing.cow;
        self.vads.remove(&orig_base);
        pal.vm_map(
            self.domain,
            UserRange {
                addr: base,
                len: aligned_length,
            },
            prot,
        )?;
        if base > orig_base {
            let front = VadEntry {
                base: orig_base,
                length: base - orig_base,
                allocation_base,
                state: VadState::Reserved,
                protection: orig_protection,
                guard: orig_guard,
                cow: orig_cow,
                backing: orig_backing,
                authority_epoch: orig_epoch,
            };
            self.vads.insert(orig_base, front);
        }
        let committed = VadEntry {
            base,
            length: aligned_length,
            allocation_base,
            state: VadState::Committed,
            protection: prot,
            guard: false,
            cow,
            backing,
            authority_epoch,
        };
        self.vads.insert(base, committed);
        let end = base + aligned_length;
        let orig_end = orig_base + orig_length;
        if end < orig_end {
            let back = VadEntry {
                base: end,
                length: orig_end - end,
                allocation_base,
                state: VadState::Reserved,
                protection: orig_protection,
                guard: orig_guard,
                cow: orig_cow,
                backing: orig_backing,
                authority_epoch: orig_epoch,
            };
            self.vads.insert(end, back);
        }
        Ok(())
    }

    pub fn commit(
        &mut self,
        pal: &mut dyn Pal,
        base: u64,
        length: u64,
        prot: VmProtection,
        backing: BackingKind,
        authority_epoch: u64,
    ) -> Result<(), NtStatus> {
        self.commit_inner(pal, base, length, prot, backing, authority_epoch, false)
    }

    pub fn decommit(&mut self, pal: &mut dyn Pal, base: u64, length: u64) -> Result<(), NtStatus> {
        if length == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let aligned_length = align_up(length, PAGE_SIZE);
        let (key, existing) = match find_entry(&self.vads, base, aligned_length) {
            Some(v) => v,
            None => return Err(STATUS_MEMORY_NOT_ALLOCATED),
        };
        if existing.state != VadState::Committed {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        }
        let allocation_base = existing.allocation_base;
        let orig_base = *key;
        let orig_length = existing.length;
        let orig_epoch = existing.authority_epoch;
        let orig_backing = existing.backing;
        let orig_protection = existing.protection;
        let orig_guard = existing.guard;
        let orig_cow = existing.cow;
        self.vads.remove(&orig_base);
        pal.vm_unmap(
            self.domain,
            UserRange {
                addr: base,
                len: aligned_length,
            },
        )?;
        if base > orig_base {
            let front = VadEntry {
                base: orig_base,
                length: base - orig_base,
                allocation_base,
                state: VadState::Committed,
                protection: orig_protection,
                guard: orig_guard,
                cow: orig_cow,
                backing: orig_backing,
                authority_epoch: orig_epoch,
            };
            self.vads.insert(orig_base, front);
        }
        let reserved = VadEntry {
            base,
            length: aligned_length,
            allocation_base,
            state: VadState::Reserved,
            protection: VmProtection::None,
            guard: false,
            cow: false,
            backing: BackingKind::Anonymous,
            authority_epoch: orig_epoch,
        };
        self.vads.insert(base, reserved);
        let end = base + aligned_length;
        let orig_end = orig_base + orig_length;
        if end < orig_end {
            let back = VadEntry {
                base: end,
                length: orig_end - end,
                allocation_base,
                state: VadState::Committed,
                protection: orig_protection,
                guard: orig_guard,
                cow: orig_cow,
                backing: orig_backing,
                authority_epoch: orig_epoch,
            };
            self.vads.insert(end, back);
        }
        Ok(())
    }

    pub fn release(&mut self, pal: &mut dyn Pal, allocation_base: u64) -> Result<(), NtStatus> {
        let keys: Vec<u64> = self
            .vads
            .iter()
            .filter(|(_, e)| e.allocation_base == allocation_base)
            .map(|(k, _)| *k)
            .collect();
        if keys.is_empty() {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        }
        for key in keys {
            if let Some(entry) = self.vads.remove(&key) {
                if entry.state == VadState::Committed {
                    pal.vm_unmap(
                        self.domain,
                        UserRange {
                            addr: entry.base,
                            len: entry.length,
                        },
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn protect(
        &mut self,
        pal: &mut dyn Pal,
        base: u64,
        length: u64,
        new_prot: VmProtection,
        guard: bool,
    ) -> Result<VmProtection, NtStatus> {
        if length == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let aligned_length = align_up(length, PAGE_SIZE);
        let (key, existing) = match find_entry(&self.vads, base, aligned_length) {
            Some(v) => v,
            None => return Err(STATUS_MEMORY_NOT_ALLOCATED),
        };
        if existing.state != VadState::Committed {
            return Err(STATUS_MEMORY_NOT_ALLOCATED);
        }
        let old_prot = existing.protection;
        let key_copy = *key;
        pal.vm_protect(
            self.domain,
            UserRange {
                addr: base,
                len: aligned_length,
            },
            new_prot,
        )?;
        if let Some(entry) = self.vads.get_mut(&key_copy) {
            entry.protection = new_prot;
            entry.guard = guard;
        }
        Ok(old_prot)
    }

    pub fn handle_guard_fault(&mut self, addr: u64) -> Result<bool, NtStatus> {
        if let Some((key, entry)) = find_containing(&self.vads, addr) {
            if entry.state == VadState::Committed && entry.guard {
                let k = *key;
                if let Some(e) = self.vads.get_mut(&k) {
                    e.guard = false;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn map_cow(
        &mut self,
        pal: &mut dyn Pal,
        base: u64,
        length: u64,
        data_id: u64,
        offset: u64,
        authority_epoch: u64,
    ) -> Result<(), NtStatus> {
        let backing = BackingKind::File {
            data_id,
            offset,
            shared: false,
        };
        self.commit_inner(
            pal,
            base,
            length,
            VmProtection::ReadOnly,
            backing,
            authority_epoch,
            true,
        )
    }

    pub fn handle_cow_write_fault(
        &mut self,
        pal: &mut dyn Pal,
        addr: u64,
    ) -> Result<bool, NtStatus> {
        if let Some((key, entry)) = find_containing(&self.vads, addr) {
            if entry.state == VadState::Committed && entry.cow {
                let k = *key;
                let page_base = addr & !(PAGE_SIZE - 1);
                pal.vm_protect(
                    self.domain,
                    UserRange {
                        addr: page_base,
                        len: PAGE_SIZE,
                    },
                    VmProtection::ReadWrite,
                )?;
                if let Some(e) = self.vads.get_mut(&k) {
                    e.backing = BackingKind::Anonymous;
                    e.cow = false;
                    e.protection = VmProtection::ReadWrite;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn revoke_file_backed(
        &mut self,
        pal: &mut dyn Pal,
        new_authority_epoch: u64,
    ) -> Result<usize, NtStatus> {
        let mut to_revoke: Vec<u64> = Vec::new();
        for (key, entry) in self.vads.iter() {
            if entry.state == VadState::Committed
                && entry.authority_epoch < new_authority_epoch
                && matches!(
                    entry.backing,
                    BackingKind::File { .. } | BackingKind::Image { .. }
                )
                && !entry.cow
            {
                to_revoke.push(*key);
            }
        }
        let mut count = 0usize;
        for key in to_revoke {
            if let Some(entry) = self.vads.get(&key) {
                let (base, length) = (entry.base, entry.length);
                pal.vm_unmap(
                    self.domain,
                    UserRange {
                        addr: base,
                        len: length,
                    },
                )?;
                count += 1;
                if let Some(e) = self.vads.get_mut(&key) {
                    e.state = VadState::Reserved;
                    e.protection = VmProtection::None;
                    e.guard = false;
                    e.cow = false;
                }
            }
        }
        Ok(count)
    }

    pub fn query(&self, addr: u64) -> Option<&VadEntry> {
        self.vads
            .values()
            .find(|e| addr >= e.base && addr < e.base + e.length)
    }

    pub fn vad_count(&self) -> usize {
        self.vads.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    use rustnt_pal::{
        AuditEventKind, Completion, ObjectCheckResult, ObjectOpenMode, RequestKey,
        StoreCommitResult, SubjectRef,
    };

    struct FakePal {
        reserves: Vec<(u64, u64)>,
        maps: Vec<(u64, u64)>,
        unmaps: Vec<(u64, u64)>,
        protects: Vec<(u64, u64, VmProtection)>,
    }

    impl FakePal {
        fn new() -> Self {
            Self {
                reserves: Vec::new(),
                maps: Vec::new(),
                unmaps: Vec::new(),
                protects: Vec::new(),
            }
        }
    }

    impl Pal for FakePal {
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
        fn vm_reserve(&mut self, _domain: ResourceRef, range: UserRange) -> Result<(), NtStatus> {
            self.reserves.push((range.addr, range.len));
            Ok(())
        }
        fn vm_map(
            &mut self,
            _domain: ResourceRef,
            range: UserRange,
            _prot: VmProtection,
        ) -> Result<(), NtStatus> {
            self.maps.push((range.addr, range.len));
            Ok(())
        }
        fn vm_protect(
            &mut self,
            _domain: ResourceRef,
            range: UserRange,
            prot: VmProtection,
        ) -> Result<(), NtStatus> {
            self.protects.push((range.addr, range.len, prot));
            Ok(())
        }
        fn vm_unmap(&mut self, _domain: ResourceRef, range: UserRange) -> Result<(), NtStatus> {
            self.unmaps.push((range.addr, range.len));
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
            1
        }
    }

    fn dummy_ref() -> ResourceRef {
        ResourceRef {
            slot: 1,
            generation: 1,
        }
    }

    #[test]
    fn reserve_commit_decommit_release() {
        let mut pal = FakePal::new();
        let mut aspace = AddressSpace::new(dummy_ref());
        let base = aspace.reserve(&mut pal, 0x10000, PAGE_SIZE, 1).unwrap();
        assert_eq!(base, 0x10000);
        assert_eq!(aspace.vad_count(), 1);
        assert_eq!(aspace.query(0x10000).unwrap().state, VadState::Reserved);
        aspace
            .commit(
                &mut pal,
                0x10000,
                PAGE_SIZE,
                VmProtection::ReadWrite,
                BackingKind::Anonymous,
                1,
            )
            .unwrap();
        assert_eq!(aspace.query(0x10000).unwrap().state, VadState::Committed);
        aspace.decommit(&mut pal, 0x10000, PAGE_SIZE).unwrap();
        assert_eq!(aspace.query(0x10000).unwrap().state, VadState::Reserved);
        assert_eq!(aspace.query(0x10000).unwrap().allocation_base, 0x10000);
        aspace.release(&mut pal, 0x10000).unwrap();
        assert_eq!(aspace.vad_count(), 0);
        assert!(aspace.release(&mut pal, 0x10000).is_err());
    }

    #[test]
    fn overlap_conflict() {
        let mut pal = FakePal::new();
        let mut aspace = AddressSpace::new(dummy_ref());
        aspace.reserve(&mut pal, 0x10000, PAGE_SIZE, 1).unwrap();
        let err = aspace.reserve(&mut pal, 0x10000, PAGE_SIZE, 1).unwrap_err();
        assert_eq!(err, STATUS_CONFLICTING_ADDRESSES);
    }

    #[test]
    fn guard_page_one_shot() {
        let mut pal = FakePal::new();
        let mut aspace = AddressSpace::new(dummy_ref());
        aspace.reserve(&mut pal, 0x10000, PAGE_SIZE, 1).unwrap();
        aspace
            .commit(
                &mut pal,
                0x10000,
                PAGE_SIZE,
                VmProtection::ReadWrite,
                BackingKind::Anonymous,
                1,
            )
            .unwrap();
        aspace
            .protect(&mut pal, 0x10000, PAGE_SIZE, VmProtection::ReadWrite, true)
            .unwrap();
        assert!(aspace.handle_guard_fault(0x10000).unwrap());
        assert!(!aspace.query(0x10000).unwrap().guard);
        assert!(!aspace.handle_guard_fault(0x10000).unwrap());
    }

    #[test]
    fn cow_detach_survives_file_backed_revoke() {
        let mut pal = FakePal::new();
        let mut aspace = AddressSpace::new(dummy_ref());
        aspace.reserve(&mut pal, 0x10000, PAGE_SIZE, 1).unwrap();
        aspace
            .map_cow(&mut pal, 0x10000, PAGE_SIZE, 42, 0, 1)
            .unwrap();
        assert!(aspace.handle_cow_write_fault(&mut pal, 0x10000).unwrap());
        let entry = aspace.query(0x10000).unwrap();
        assert_eq!(entry.backing, BackingKind::Anonymous);
        assert!(!entry.cow);
        assert_eq!(entry.protection, VmProtection::ReadWrite);
        let revoked = aspace.revoke_file_backed(&mut pal, 2).unwrap();
        assert_eq!(revoked, 0);
        assert_eq!(aspace.query(0x10000).unwrap().state, VadState::Committed);
    }

    #[test]
    fn file_backed_revoke_invalidation() {
        let mut pal = FakePal::new();
        let mut aspace = AddressSpace::new(dummy_ref());
        aspace.reserve(&mut pal, 0x10000, PAGE_SIZE, 1).unwrap();
        aspace
            .commit(
                &mut pal,
                0x10000,
                PAGE_SIZE,
                VmProtection::ReadOnly,
                BackingKind::File {
                    data_id: 7,
                    offset: 0,
                    shared: true,
                },
                1,
            )
            .unwrap();
        let revoked = aspace.revoke_file_backed(&mut pal, 2).unwrap();
        assert_eq!(revoked, 1);
        assert_eq!(aspace.query(0x10000).unwrap().state, VadState::Reserved);
    }
}
