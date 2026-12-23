#![no_std]
extern crate alloc;

use alloc::collections::BTreeSet;
use rustnt_abi::{NtStatus, STATUS_SUCCESS};
use rustnt_pal::{AuditEventKind, Completion, Pal, RequestKey, ResourceRef};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DomainHealth {
    Healthy,
    Panicking,
    Restarting,
    Halted,
}

pub struct DomainSupervisor {
    pub boot_epoch: u64,
    pub active_domain_epoch: u64,
    pub active_domain: Option<ResourceRef>,
    pub health: DomainHealth,
    pub retired_epochs: BTreeSet<u64>,
    pub recovery_count: u64,
    pub next_seq: u64,
}

impl DomainSupervisor {
    pub fn new(boot_epoch: u64) -> Self {
        Self {
            boot_epoch,
            active_domain_epoch: 0,
            active_domain: None,
            health: DomainHealth::Healthy,
            retired_epochs: BTreeSet::new(),
            recovery_count: 0,
            next_seq: 0,
        }
    }

    pub fn start_domain(
        &mut self,
        pal: &mut dyn Pal,
        quota_pages: u64,
    ) -> Result<ResourceRef, NtStatus> {
        self.active_domain_epoch += 1;
        let domain = pal.domain_create(quota_pages)?;
        self.active_domain = Some(domain);
        self.health = DomainHealth::Healthy;
        let key = self.next_request_key();
        let _ = pal.audit_emit(key, AuditEventKind::DomainStart, STATUS_SUCCESS);
        Ok(domain)
    }

    pub fn next_request_key(&mut self) -> RequestKey {
        let key = RequestKey {
            boot_epoch: self.boot_epoch,
            domain_epoch: self.active_domain_epoch,
            seq: self.next_seq,
        };
        self.next_seq += 1;
        key
    }

    pub fn accept_completion(&self, completion: &Completion) -> bool {
        completion.key.boot_epoch == self.boot_epoch
            && completion.key.domain_epoch == self.active_domain_epoch
            && !self.retired_epochs.contains(&completion.key.domain_epoch)
            && self.health == DomainHealth::Healthy
    }

    pub fn handle_domain_panic(
        &mut self,
        pal: &mut dyn Pal,
        quota_pages: u64,
    ) -> Result<ResourceRef, NtStatus> {
        self.health = DomainHealth::Panicking;
        if let Some(old) = self.active_domain.take() {
            self.retired_epochs.insert(self.active_domain_epoch);
            pal.domain_destroy(old)?;
        }
        let key = self.next_request_key();
        let _ = pal.audit_emit(key, AuditEventKind::PanicRecovery, STATUS_SUCCESS);
        self.recovery_count += 1;
        self.start_domain(pal, quota_pages)
    }

    pub fn halt_for_cosm_panic(&mut self, pal: &mut dyn Pal) {
        if self.active_domain_epoch != 0 {
            self.retired_epochs.insert(self.active_domain_epoch);
        }
        self.active_domain = None;
        self.health = DomainHealth::Halted;
        let key = self.next_request_key();
        let _ = pal.audit_emit(key, AuditEventKind::DomainStop, STATUS_SUCCESS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use rustnt_abi::STATUS_NOT_IMPLEMENTED;
    use rustnt_pal::{AuditRecord, UserRange};
    use rustnt_pal::{
        ObjectCheckResult, ObjectOpenMode, StoreCommitResult, SubjectRef, VmProtection,
    };

    struct MockPal {
        next_id: u64,
        destroyed: Vec<ResourceRef>,
        audits: Vec<AuditRecord>,
    }

    impl MockPal {
        fn new() -> Self {
            Self {
                next_id: 1,
                destroyed: Vec::new(),
                audits: Vec::new(),
            }
        }
    }

    impl Pal for MockPal {
        fn domain_create(&mut self, _quota_pages: u64) -> Result<ResourceRef, NtStatus> {
            let id = self.next_id;
            self.next_id += 1;
            Ok(ResourceRef {
                slot: id,
                generation: 1,
            })
        }
        fn domain_destroy(&mut self, domain: ResourceRef) -> Result<(), NtStatus> {
            self.destroyed.push(domain);
            Ok(())
        }
        fn task_create(&mut self, _domain: ResourceRef) -> Result<ResourceRef, NtStatus> {
            let id = self.next_id;
            self.next_id += 1;
            Ok(ResourceRef {
                slot: id,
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
            Err(ObjectCheckResult::Denied)
        }
        fn object_check(
            &self,
            _namespace_hash: u64,
            _subject: SubjectRef,
            _mode: ObjectOpenMode,
        ) -> ObjectCheckResult {
            ObjectCheckResult::Denied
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
            Ok(false)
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
            Err(STATUS_NOT_IMPLEMENTED)
        }
        fn revoke_barrier(&mut self, _authority_epoch: u64) -> Result<(), NtStatus> {
            Ok(())
        }
        fn audit_emit(
            &mut self,
            key: RequestKey,
            kind: AuditEventKind,
            status: NtStatus,
        ) -> Result<u64, NtStatus> {
            self.audits.push(AuditRecord { key, kind, status });
            Ok(self.audits.len() as u64)
        }
        fn current_authority_epoch(&self) -> u64 {
            0
        }
    }

    fn completion(key: RequestKey) -> Completion {
        Completion {
            key,
            status: STATUS_SUCCESS,
            information: 0,
        }
    }

    #[test]
    fn stale_completion_rejected_after_restart() {
        let mut pal = MockPal::new();
        let mut sup = DomainSupervisor::new(42);
        let _ = sup.start_domain(&mut pal, 1024).unwrap();
        let stale_key = sup.next_request_key();
        let stale = completion(stale_key);
        assert!(sup.accept_completion(&stale));

        let _ = sup.handle_domain_panic(&mut pal, 1024).unwrap();
        assert_eq!(sup.recovery_count, 1);
        assert!(sup.retired_epochs.contains(&stale_key.domain_epoch));
        assert!(!sup.accept_completion(&stale));

        let fresh_key = sup.next_request_key();
        assert!(sup.accept_completion(&completion(fresh_key)));
    }

    #[test]
    fn request_keys_monotonic_and_unique() {
        let mut pal = MockPal::new();
        let mut sup = DomainSupervisor::new(7);
        let _ = sup.start_domain(&mut pal, 512).unwrap();
        let k1 = sup.next_request_key();
        let k2 = sup.next_request_key();
        let k3 = sup.next_request_key();
        assert!(k1.seq < k2.seq && k2.seq < k3.seq);
        assert_ne!(k1, k2);
        assert_ne!(k2, k3);
        assert_eq!(k1.boot_epoch, 7);
        assert_eq!(k1.domain_epoch, k2.domain_epoch);
        assert_eq!(sup.next_seq, 4);
    }

    #[test]
    fn halt_for_cosm_panic_prevents_accepting() {
        let mut pal = MockPal::new();
        let mut sup = DomainSupervisor::new(99);
        let _ = sup.start_domain(&mut pal, 512).unwrap();
        let key = sup.next_request_key();
        assert!(sup.accept_completion(&completion(key)));

        sup.halt_for_cosm_panic(&mut pal);
        assert_eq!(sup.health, DomainHealth::Halted);
        assert!(sup.active_domain.is_none());
        assert!(sup.retired_epochs.contains(&key.domain_epoch));
        assert!(!sup.accept_completion(&completion(key)));
        assert!(pal
            .audits
            .iter()
            .any(|r| r.kind == AuditEventKind::DomainStop));
    }
}
