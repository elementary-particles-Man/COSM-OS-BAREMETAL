use super::*;
use alloc::collections::BTreeMap;

use rustnt_abi::{STATUS_ACCESS_DENIED, STATUS_INVALID_HANDLE};

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectionId {
    pub slot: u32,
    pub generation: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionRecord {
    pub id: SectionId,
    pub kind: SectionKind,
    pub size: u64,
    pub data_id: Option<u64>,
    pub authority_epoch: u64,
    pub refs: u64,
    pub active_mappings: u64,
    pub revoked: bool,
}

pub struct SectionMapRequest {
    pub section_id: SectionId,
    pub base: u64,
    pub offset: u64,
    pub length: u64,
    pub prot: VmProtection,
    pub shared: bool,
    pub cow: bool,
    pub authority_epoch: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PageFaultAccess {
    Read,
    Write,
    Execute,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PageFaultOutcome {
    GuardCleared,
    CowDetached,
    AccessDenied,
    AccessViolation,
    Unhandled,
}

pub struct SectionManager {
    sections: BTreeMap<SectionId, SectionRecord>,
    next_slot: u32,
    next_generation: u32,
}

impl SectionManager {
    pub fn new() -> Self {
        Self {
            sections: BTreeMap::new(),
            next_slot: 0,
            next_generation: 1,
        }
    }

    pub fn create_section(
        &mut self,
        kind: SectionKind,
        size: u64,
        data_id: Option<u64>,
        authority_epoch: u64,
    ) -> Result<SectionId, NtStatus> {
        if size == 0 {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if size.checked_add(PAGE_SIZE - 1).is_none() {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if matches!(kind, SectionKind::File | SectionKind::Image) && data_id.is_none() {
            return Err(STATUS_INVALID_PARAMETER);
        }
        let id = SectionId {
            slot: self.next_slot,
            generation: self.next_generation,
        };
        self.next_slot = self.next_slot.wrapping_add(1);
        self.next_generation = self.next_generation.wrapping_add(1);
        let record = SectionRecord {
            id,
            kind,
            size,
            data_id,
            authority_epoch,
            refs: 1,
            active_mappings: 0,
            revoked: false,
        };
        self.sections.insert(id, record);
        Ok(id)
    }

    pub fn get(&self, id: SectionId) -> Option<&SectionRecord> {
        self.sections.get(&id)
    }

    pub fn add_ref(&mut self, id: SectionId) -> Result<u64, NtStatus> {
        match self.sections.get_mut(&id) {
            Some(record) => {
                record.refs = record.refs.saturating_add(1);
                Ok(record.refs)
            }
            None => Err(STATUS_INVALID_HANDLE),
        }
    }

    pub fn release_ref(&mut self, id: SectionId) -> Result<bool, NtStatus> {
        let Some(record) = self.sections.get_mut(&id) else {
            return Err(STATUS_INVALID_HANDLE);
        };
        if record.refs == 0 {
            return Err(STATUS_INVALID_HANDLE);
        }
        record.refs -= 1;
        if record.refs == 0 && record.active_mappings == 0 {
            self.sections.remove(&id);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn map_into(
        &mut self,
        pal: &mut dyn Pal,
        addr_space: &mut AddressSpace,
        req: &SectionMapRequest,
    ) -> Result<u64, NtStatus> {
        if req.prot == VmProtection::ExecuteReadWrite {
            return Err(STATUS_ACCESS_DENIED);
        }
        let Some(record) = self.sections.get(&req.section_id) else {
            return Err(STATUS_INVALID_HANDLE);
        };
        if record.revoked {
            return Err(STATUS_ACCESS_DENIED);
        }
        let end = req
            .offset
            .checked_add(req.length)
            .ok_or(STATUS_INVALID_PARAMETER)?;
        if end > record.size {
            return Err(STATUS_INVALID_PARAMETER);
        }
        if req.base.checked_add(req.length).is_none() {
            return Err(STATUS_ACCESS_VIOLATION);
        }
        let backing = match record.kind {
            SectionKind::Anonymous => BackingKind::Anonymous,
            SectionKind::File => BackingKind::File {
                data_id: record.data_id.unwrap_or(0),
                offset: req.offset,
                shared: req.shared,
            },
            SectionKind::Image => BackingKind::Image {
                data_id: record.data_id.unwrap_or(0),
                offset: req.offset,
            },
        };
        let reserved_base = addr_space.reserve(pal, req.base, req.length, req.authority_epoch)?;
        let result = if req.cow {
            addr_space.map_cow(
                pal,
                reserved_base,
                req.length,
                record.data_id.unwrap_or(0),
                req.offset,
                req.authority_epoch,
            )
        } else {
            addr_space.commit(
                pal,
                reserved_base,
                req.length,
                req.prot,
                backing,
                req.authority_epoch,
            )
        };
        if let Err(status) = result {
            let _ = addr_space.release(pal, reserved_base);
            return Err(status);
        }
        if let Some(record) = self.sections.get_mut(&req.section_id) {
            record.active_mappings = record.active_mappings.saturating_add(1);
            record.refs = record.refs.saturating_add(1);
        }
        Ok(reserved_base)
    }

    pub fn unmap_from(
        &mut self,
        pal: &mut dyn Pal,
        addr_space: &mut AddressSpace,
        id: SectionId,
        allocation_base: u64,
    ) -> Result<bool, NtStatus> {
        addr_space.release(pal, allocation_base)?;
        if let Some(record) = self.sections.get_mut(&id) {
            record.active_mappings = record.active_mappings.saturating_sub(1);
        }
        self.release_ref(id)
    }

    pub fn revoke_data_id(&mut self, data_id: u64, new_authority_epoch: u64) -> usize {
        let mut count = 0usize;
        for record in self.sections.values_mut() {
            if matches!(record.kind, SectionKind::File | SectionKind::Image)
                && record.data_id == Some(data_id)
                && record.authority_epoch < new_authority_epoch
            {
                record.revoked = true;
                count += 1;
            }
        }
        count
    }

    pub fn handle_page_fault(
        &mut self,
        pal: &mut dyn Pal,
        addr_space: &mut AddressSpace,
        addr: u64,
        access: PageFaultAccess,
        current_authority_epoch: u64,
    ) -> Result<PageFaultOutcome, NtStatus> {
        let Some(entry) = addr_space.query(addr) else {
            return Ok(PageFaultOutcome::Unhandled);
        };
        let guard = entry.guard;
        let state = entry.state;
        let cow = entry.cow;
        let kind = entry.backing;
        let authority_epoch = entry.authority_epoch;
        let prot = entry.protection;
        if guard {
            addr_space.handle_guard_fault(addr)?;
            return Ok(PageFaultOutcome::GuardCleared);
        }
        if state != VadState::Committed {
            return Ok(PageFaultOutcome::AccessViolation);
        }
        if matches!(kind, BackingKind::File { .. } | BackingKind::Image { .. })
            && !cow
            && authority_epoch < current_authority_epoch
        {
            return Ok(PageFaultOutcome::AccessDenied);
        }
        if access == PageFaultAccess::Write && cow {
            addr_space.handle_cow_write_fault(pal, addr)?;
            return Ok(PageFaultOutcome::CowDetached);
        }
        let denied = match access {
            PageFaultAccess::Read => matches!(prot, VmProtection::None),
            PageFaultAccess::Write => matches!(
                prot,
                VmProtection::None | VmProtection::ReadOnly | VmProtection::ExecuteRead
            ),
            PageFaultAccess::Execute => matches!(
                prot,
                VmProtection::None | VmProtection::ReadOnly | VmProtection::ReadWrite
            ),
        };
        if denied {
            return Ok(PageFaultOutcome::AccessDenied);
        }
        Ok(PageFaultOutcome::Unhandled)
    }

    pub fn section_count(&self) -> usize {
        self.sections.len()
    }
}

impl Default for SectionManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_pal::{
        AuditEventKind, Completion, MockPal, ObjectCheckResult, ObjectOpenMode, RequestKey,
        ResourceRef, StoreCommitResult, SubjectRef,
    };

    fn make_req(id: SectionId, base: u64, length: u64) -> SectionMapRequest {
        SectionMapRequest {
            section_id: id,
            base,
            offset: 0,
            length,
            prot: VmProtection::ReadWrite,
            shared: false,
            cow: false,
            authority_epoch: 1,
        }
    }

    fn make_aspace(pal: &mut MockPal) -> AddressSpace {
        let domain = pal.domain_create(0x10000).unwrap();
        AddressSpace::new(domain)
    }

    #[test]
    fn section_lifetime_separated_from_address_space() {
        let mut mgr = SectionManager::new();
        let id = mgr
            .create_section(SectionKind::Anonymous, 0x1000, None, 1)
            .unwrap();
        assert_eq!(mgr.section_count(), 1);
        assert_eq!(mgr.get(id).unwrap().refs, 1);
        let mut pal = MockPal::new();
        let mut aspace = make_aspace(&mut pal);
        let base = mgr
            .map_into(&mut pal, &mut aspace, &make_req(id, 0x10000, 0x1000))
            .unwrap();
        assert_eq!(mgr.get(id).unwrap().active_mappings, 1);
        assert_eq!(mgr.get(id).unwrap().refs, 2);
        mgr.unmap_from(&mut pal, &mut aspace, id, base).unwrap();
        assert_eq!(mgr.get(id).unwrap().active_mappings, 0);
        assert_eq!(mgr.get(id).unwrap().refs, 1);
        assert!(mgr.release_ref(id).unwrap());
        assert_eq!(mgr.section_count(), 0);
    }

    #[test]
    fn multi_address_space_mapping_and_symmetric_unmap() {
        let mut mgr = SectionManager::new();
        let id = mgr
            .create_section(SectionKind::Anonymous, 0x2000, None, 1)
            .unwrap();
        let mut pal = MockPal::new();
        let mut a1 = make_aspace(&mut pal);
        let mut a2 = make_aspace(&mut pal);
        let b1 = mgr
            .map_into(&mut pal, &mut a1, &make_req(id, 0x10000, 0x1000))
            .unwrap();
        let b2 = mgr
            .map_into(&mut pal, &mut a2, &make_req(id, 0x20000, 0x1000))
            .unwrap();
        assert_eq!(mgr.get(id).unwrap().active_mappings, 2);
        mgr.unmap_from(&mut pal, &mut a1, id, b1).unwrap();
        assert_eq!(mgr.get(id).unwrap().active_mappings, 1);
        mgr.unmap_from(&mut pal, &mut a2, id, b2).unwrap();
        assert_eq!(mgr.get(id).unwrap().active_mappings, 0);
    }

    #[test]
    fn wx_mapping_denied_no_leak() {
        let mut mgr = SectionManager::new();
        let id = mgr
            .create_section(SectionKind::Anonymous, 0x1000, None, 1)
            .unwrap();
        let mut pal = MockPal::new();
        let mut aspace = make_aspace(&mut pal);
        let mut req = make_req(id, 0x10000, 0x1000);
        req.prot = VmProtection::ExecuteReadWrite;
        assert_eq!(
            mgr.map_into(&mut pal, &mut aspace, &req).unwrap_err(),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(mgr.get(id).unwrap().active_mappings, 0);
        assert_eq!(mgr.get(id).unwrap().refs, 1);
    }

    #[test]
    fn offset_overflow_rejected() {
        let mut mgr = SectionManager::new();
        let id = mgr
            .create_section(SectionKind::Anonymous, 0x1000, None, 1)
            .unwrap();
        let mut pal = MockPal::new();
        let mut aspace = make_aspace(&mut pal);
        let mut req = make_req(id, 0x10000, 0x1000);
        req.offset = u64::MAX - 0x10;
        assert_eq!(
            mgr.map_into(&mut pal, &mut aspace, &req).unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
    }

    #[test]
    fn partial_commit_failure_rolls_back() {
        struct FailingPal {
            inner: MockPal,
            fail_next_commit: bool,
        }
        impl FailingPal {
            fn new() -> Self {
                Self {
                    inner: MockPal::new(),
                    fail_next_commit: true,
                }
            }
        }
        impl Pal for FailingPal {
            fn domain_create(&mut self, quota_pages: u64) -> Result<ResourceRef, NtStatus> {
                self.inner.domain_create(quota_pages)
            }
            fn domain_destroy(&mut self, domain: ResourceRef) -> Result<(), NtStatus> {
                self.inner.domain_destroy(domain)
            }
            fn task_create(&mut self, domain: ResourceRef) -> Result<ResourceRef, NtStatus> {
                self.inner.task_create(domain)
            }
            fn vm_reserve(
                &mut self,
                domain: ResourceRef,
                range: UserRange,
            ) -> Result<(), NtStatus> {
                self.inner.vm_reserve(domain, range)
            }
            fn vm_map(
                &mut self,
                domain: ResourceRef,
                range: UserRange,
                prot: VmProtection,
            ) -> Result<(), NtStatus> {
                if self.fail_next_commit {
                    self.fail_next_commit = false;
                    return Err(STATUS_ACCESS_VIOLATION);
                }
                self.inner.vm_map(domain, range, prot)
            }
            fn vm_protect(
                &mut self,
                domain: ResourceRef,
                range: UserRange,
                prot: VmProtection,
            ) -> Result<(), NtStatus> {
                self.inner.vm_protect(domain, range, prot)
            }
            fn vm_unmap(&mut self, domain: ResourceRef, range: UserRange) -> Result<(), NtStatus> {
                self.inner.vm_unmap(domain, range)
            }
            fn wait_arm(
                &mut self,
                task: ResourceRef,
                wait_seq: u64,
                deadline_ns: Option<u64>,
            ) -> Result<(), NtStatus> {
                self.inner.wait_arm(task, wait_seq, deadline_ns)
            }
            fn wait_wake(
                &mut self,
                task: ResourceRef,
                wait_seq: u64,
                status: NtStatus,
            ) -> Result<bool, NtStatus> {
                self.inner.wait_wake(task, wait_seq, status)
            }
            fn object_open(
                &mut self,
                namespace_hash: u64,
                subject: SubjectRef,
                mode: ObjectOpenMode,
            ) -> Result<ResourceRef, ObjectCheckResult> {
                self.inner.object_open(namespace_hash, subject, mode)
            }
            fn object_check(
                &self,
                namespace_hash: u64,
                subject: SubjectRef,
                mode: ObjectOpenMode,
            ) -> ObjectCheckResult {
                self.inner.object_check(namespace_hash, subject, mode)
            }
            fn io_submit(
                &mut self,
                key: RequestKey,
                target: ResourceRef,
                offset: u64,
                len: u64,
                is_write: bool,
            ) -> Result<(), NtStatus> {
                self.inner.io_submit(key, target, offset, len, is_write)
            }
            fn io_cancel(&mut self, key: RequestKey) -> Result<bool, NtStatus> {
                self.inner.io_cancel(key)
            }
            fn io_query(&self, key: RequestKey) -> Option<Completion> {
                self.inner.io_query(key)
            }
            fn store_commit(
                &mut self,
                key: RequestKey,
                data_id: u64,
                expected_gen: u64,
            ) -> Result<StoreCommitResult, NtStatus> {
                self.inner.store_commit(key, data_id, expected_gen)
            }
            fn revoke_barrier(&mut self, authority_epoch: u64) -> Result<(), NtStatus> {
                self.inner.revoke_barrier(authority_epoch)
            }
            fn audit_emit(
                &mut self,
                key: RequestKey,
                kind: AuditEventKind,
                status: NtStatus,
            ) -> Result<u64, NtStatus> {
                self.inner.audit_emit(key, kind, status)
            }
            fn current_authority_epoch(&self) -> u64 {
                self.inner.current_authority_epoch()
            }
        }
        let mut mgr = SectionManager::new();
        let id = mgr
            .create_section(SectionKind::Anonymous, 0x1000, None, 1)
            .unwrap();
        let mut pal = FailingPal::new();
        let domain = pal.domain_create(0x10000).unwrap();
        let mut aspace = AddressSpace::new(domain);
        let result = mgr.map_into(&mut pal, &mut aspace, &make_req(id, 0x10000, 0x1000));
        assert!(result.is_err());
        assert_eq!(mgr.get(id).unwrap().active_mappings, 0);
        assert_eq!(mgr.get(id).unwrap().refs, 1);
        assert!(aspace.query(0x10000).is_none());
    }

    #[test]
    fn page_fault_guard_cow_and_revoked_file_image() {
        let mut mgr = SectionManager::new();
        let mut pal = MockPal::new();
        let mut aspace = make_aspace(&mut pal);
        let id = mgr
            .create_section(SectionKind::File, 0x1000, Some(42), 1)
            .unwrap();
        let mut req = make_req(id, 0x10000, 0x1000);
        req.cow = true;
        let base = mgr.map_into(&mut pal, &mut aspace, &req).unwrap();
        assert_eq!(
            mgr.handle_page_fault(&mut pal, &mut aspace, base, PageFaultAccess::Write, 1)
                .unwrap(),
            PageFaultOutcome::CowDetached
        );
        mgr.revoke_data_id(42, 2);
        assert!(mgr.get(id).unwrap().revoked);
        let mut req2 = make_req(id, 0x20000, 0x1000);
        req2.authority_epoch = 2;
        assert_eq!(
            mgr.map_into(&mut pal, &mut aspace, &req2).unwrap_err(),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(
            mgr.handle_page_fault(&mut pal, &mut aspace, 0xDEAD0000, PageFaultAccess::Read, 1)
                .unwrap(),
            PageFaultOutcome::Unhandled
        );
    }

    #[test]
    fn stale_section_generation_rejected() {
        let mut mgr = SectionManager::new();
        let id = mgr
            .create_section(SectionKind::Anonymous, 0x1000, None, 1)
            .unwrap();
        assert!(mgr.release_ref(id).unwrap());
        let stale = SectionId {
            slot: id.slot,
            generation: id.generation.wrapping_add(1),
        };
        assert!(mgr.get(stale).is_none());
        assert_eq!(mgr.add_ref(stale).unwrap_err(), STATUS_INVALID_HANDLE);
        assert_eq!(mgr.release_ref(stale).unwrap_err(), STATUS_INVALID_HANDLE);
    }
}
