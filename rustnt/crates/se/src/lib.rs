#![no_std]
extern crate alloc;

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use rustnt_abi::{NtStatus, STATUS_ACCESS_DENIED, STATUS_OBJECT_NAME_NOT_FOUND};
use rustnt_pal::{ObjectCheckResult, ObjectOpenMode, Pal, SubjectRef};

pub mod impersonation;
pub use impersonation::*;

pub type AccessMask = u32;

pub const GENERIC_READ: AccessMask = 0x8000_0000;
pub const GENERIC_WRITE: AccessMask = 0x4000_0000;
pub const GENERIC_EXECUTE: AccessMask = 0x2000_0000;
pub const GENERIC_ALL: AccessMask = 0x1000_0000;
pub const DELETE: AccessMask = 0x0001_0000;
pub const READ_CONTROL: AccessMask = 0x0002_0000;
pub const WRITE_DAC: AccessMask = 0x0004_0000;
pub const SYNCHRONIZE: AccessMask = 0x0010_0000;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sid {
    pub authority: u32,
    pub sub_authorities: Vec<u32>,
}

impl Sid {
    pub fn system() -> Self {
        Sid {
            authority: 1,
            sub_authorities: alloc::vec![0, 0, 0, 5, 18],
        }
    }
    pub fn admins() -> Self {
        Sid {
            authority: 1,
            sub_authorities: alloc::vec![0, 0, 0, 5, 32],
        }
    }
    pub fn user(rid: u32) -> Self {
        Sid {
            authority: 1,
            sub_authorities: alloc::vec![0, 0, 0, 5, 21, 0, 0, rid],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenericMapping {
    pub generic_read: AccessMask,
    pub generic_write: AccessMask,
    pub generic_execute: AccessMask,
    pub generic_all: AccessMask,
}

impl GenericMapping {
    pub fn map_generic(&self, mask: AccessMask) -> AccessMask {
        let mut result = mask & !(GENERIC_READ | GENERIC_WRITE | GENERIC_EXECUTE | GENERIC_ALL);
        if mask & GENERIC_READ != 0 {
            result |= self.generic_read;
        }
        if mask & GENERIC_WRITE != 0 {
            result |= self.generic_write;
        }
        if mask & GENERIC_EXECUTE != 0 {
            result |= self.generic_execute;
        }
        if mask & GENERIC_ALL != 0 {
            result |= self.generic_all;
        }
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AceKind {
    Allow,
    Deny,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ace {
    pub kind: AceKind,
    pub sid: Sid,
    pub mask: AccessMask,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityDescriptor {
    pub owner: Sid,
    pub dacl: Vec<Ace>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub user: Sid,
    pub groups: Vec<Sid>,
    pub privileges: BTreeSet<u32>,
    pub exec_epoch: u64,
    pub cosm_user_sec: u32,
    pub cosm_exec_sec: u32,
    pub impersonation_level: Option<u32>,
}

impl Token {
    pub fn effective_cosm_sec(&self) -> u32 {
        if self.impersonation_level.is_some() {
            self.cosm_user_sec.min(self.cosm_exec_sec)
        } else {
            self.cosm_user_sec
        }
    }
    pub fn has_sid(&self, sid: &Sid) -> bool {
        self.user == *sid || self.groups.iter().any(|g| g == sid)
    }
}

pub fn nt_access_check(
    token: &Token,
    sd: &SecurityDescriptor,
    desired: AccessMask,
    mapping: &GenericMapping,
) -> Result<AccessMask, NtStatus> {
    let desired_mapped = mapping.map_generic(desired);
    if desired_mapped == 0 {
        return Ok(0);
    }
    // Deny ACEs evaluated first.
    for ace in &sd.dacl {
        if ace.kind == AceKind::Deny && token.has_sid(&ace.sid) && (ace.mask & desired_mapped) != 0
        {
            return Err(STATUS_ACCESS_DENIED);
        }
    }
    let mut granted: AccessMask = 0;
    for ace in &sd.dacl {
        if ace.kind == AceKind::Allow && token.has_sid(&ace.sid) {
            granted |= ace.mask & desired_mapped;
        }
    }
    if granted & desired_mapped == desired_mapped {
        Ok(granted & desired_mapped)
    } else {
        Err(STATUS_ACCESS_DENIED)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn cosm_authorized_access_check(
    pal: &dyn Pal,
    namespace_hash: u64,
    subject: SubjectRef,
    mode: ObjectOpenMode,
    token: &Token,
    sd: &SecurityDescriptor,
    desired: AccessMask,
    mapping: &GenericMapping,
) -> Result<AccessMask, NtStatus> {
    match pal.object_check(namespace_hash, subject, mode) {
        ObjectCheckResult::Invisible => Err(STATUS_OBJECT_NAME_NOT_FOUND),
        ObjectCheckResult::Denied => Err(STATUS_ACCESS_DENIED),
        ObjectCheckResult::Allowed => nt_access_check(token, sd, desired, mapping),
    }
}

pub struct RevokeCoordinator {
    pub current_epoch: u64,
    pub pending_revoke: bool,
}

impl RevokeCoordinator {
    pub fn new(initial_epoch: u64) -> Self {
        Self {
            current_epoch: initial_epoch,
            pending_revoke: false,
        }
    }
    pub fn trigger_revoke(&mut self, pal: &mut dyn Pal, new_epoch: u64) -> Result<u64, NtStatus> {
        match pal.revoke_barrier(new_epoch) {
            Ok(()) => {
                // Prefer the PAL-reported authority epoch if it has advanced;
                // otherwise the requested epoch is the effective epoch.
                let reported = pal.current_authority_epoch();
                self.current_epoch =
                    if reported != 0 && reported != self.current_epoch && reported >= new_epoch {
                        reported
                    } else {
                        new_epoch
                    };
                self.pending_revoke = false;
                Ok(self.current_epoch)
            }
            Err(status) => {
                self.pending_revoke = true;
                Err(status)
            }
        }
    }
    pub fn is_capability_stale(&self, cap_epoch: u64) -> bool {
        cap_epoch != self.current_epoch
    }
}

impl Default for RevokeCoordinator {
    fn default() -> Self {
        Self::new(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_pal::{MockPal, ResourceRef};

    fn make_token() -> Token {
        Token {
            user: Sid::user(1000),
            groups: alloc::vec![Sid::admins()],
            privileges: BTreeSet::new(),
            exec_epoch: 1,
            cosm_user_sec: 100,
            cosm_exec_sec: 50,
            impersonation_level: None,
        }
    }

    fn make_mapping() -> GenericMapping {
        GenericMapping {
            generic_read: READ_CONTROL | SYNCHRONIZE,
            generic_write: WRITE_DAC | SYNCHRONIZE,
            generic_execute: SYNCHRONIZE,
            generic_all: GENERIC_READ
                | GENERIC_WRITE
                | GENERIC_EXECUTE
                | DELETE
                | READ_CONTROL
                | WRITE_DAC
                | SYNCHRONIZE,
        }
    }

    fn make_sd_allow() -> SecurityDescriptor {
        SecurityDescriptor {
            owner: Sid::user(1000),
            dacl: alloc::vec![Ace {
                kind: AceKind::Allow,
                sid: Sid::user(1000),
                mask: GENERIC_READ | READ_CONTROL | SYNCHRONIZE
            }],
        }
    }

    fn subject() -> SubjectRef {
        SubjectRef {
            task: ResourceRef {
                slot: 0,
                generation: 0,
            },
            exec_epoch: 1,
        }
    }

    #[test]
    fn t14_admin_denied_by_cosm() {
        let mut pal = MockPal::default();
        pal.deny_namespace(0x1234);
        let token = make_token();
        let sd = make_sd_allow();
        let result = cosm_authorized_access_check(
            &pal,
            0x1234,
            subject(),
            ObjectOpenMode::Read,
            &token,
            &sd,
            GENERIC_READ,
            &make_mapping(),
        );
        assert_eq!(result, Err(STATUS_ACCESS_DENIED));
    }

    #[test]
    fn invisible_namespace() {
        let mut pal = MockPal::default();
        pal.hide_namespace(0x9999);
        let token = make_token();
        let sd = make_sd_allow();
        let result = cosm_authorized_access_check(
            &pal,
            0x9999,
            subject(),
            ObjectOpenMode::Read,
            &token,
            &sd,
            GENERIC_READ,
            &make_mapping(),
        );
        assert_eq!(result, Err(STATUS_OBJECT_NAME_NOT_FOUND));
    }

    #[test]
    fn deny_before_allow() {
        let token = make_token();
        let sd = SecurityDescriptor {
            owner: Sid::user(1000),
            dacl: alloc::vec![
                Ace {
                    kind: AceKind::Allow,
                    sid: Sid::user(1000),
                    mask: GENERIC_READ | READ_CONTROL | SYNCHRONIZE
                },
                Ace {
                    kind: AceKind::Deny,
                    sid: Sid::user(1000),
                    mask: READ_CONTROL
                },
            ],
        };
        assert_eq!(
            nt_access_check(&token, &sd, GENERIC_READ, &make_mapping()),
            Err(STATUS_ACCESS_DENIED)
        );
    }

    #[test]
    fn allow_success() {
        let token = make_token();
        let sd = make_sd_allow();
        assert!(nt_access_check(&token, &sd, GENERIC_READ, &make_mapping()).is_ok());
    }

    #[test]
    fn revoke_failure() {
        let mut pal = MockPal::default();
        pal.set_revoke_error(Some(STATUS_ACCESS_DENIED));
        let mut coord = RevokeCoordinator::new(1);
        let result = coord.trigger_revoke(&mut pal, 2);
        assert!(result.is_err());
        assert!(coord.pending_revoke);
        assert_eq!(coord.current_epoch, 1);
        assert!(!coord.is_capability_stale(1));
        assert!(coord.is_capability_stale(0));
    }

    #[test]
    fn revoke_success() {
        let mut pal = MockPal::default();
        pal.set_revoke_error(None);
        let mut coord = RevokeCoordinator::new(1);
        assert_eq!(coord.trigger_revoke(&mut pal, 2).unwrap(), 2);
        assert_eq!(coord.current_epoch, 2);
        assert!(!coord.pending_revoke);
        assert!(coord.is_capability_stale(1));
    }

    #[test]
    fn cosm_allowed_delegates() {
        let pal = MockPal::default();
        let token = make_token();
        let sd = make_sd_allow();
        assert!(cosm_authorized_access_check(
            &pal,
            1,
            subject(),
            ObjectOpenMode::Read,
            &token,
            &sd,
            GENERIC_READ,
            &make_mapping(),
        )
        .is_ok());
    }

    #[test]
    fn effective_cosm_sec() {
        let mut token = make_token();
        assert_eq!(token.effective_cosm_sec(), 100);
        token.impersonation_level = Some(1);
        assert_eq!(token.effective_cosm_sec(), 50);
    }
}
