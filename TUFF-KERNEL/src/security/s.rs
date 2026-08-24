use core::cmp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SecId(pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum SecPermission {
    Deny = 0,
    ReadOnly = 1,
    ReadWrite = 2,
    Admin = 3,
}

impl SecPermission {
    pub fn from_bits(bits: u8) -> Self {
        match bits & 0b11 {
            0 => SecPermission::Deny,
            1 => SecPermission::ReadOnly,
            2 => SecPermission::ReadWrite,
            3 => SecPermission::Admin,
            _ => unreachable!(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecBitmap {
    raw: [u8; 64],
}

impl SecBitmap {
    pub const fn empty() -> Self {
        SecBitmap { raw: [0; 64] }
    }

    pub(crate) fn from_raw(bytes: [u8; 64]) -> Self {
        SecBitmap { raw: bytes }
    }

    pub fn as_raw(&self) -> &[u8; 64] {
        &self.raw
    }

    pub fn get(&self, secid: SecId) -> SecPermission {
        let byte_idx = (secid.0 / 4) as usize;
        let bit_shift = (secid.0 % 4) * 2;
        let bits = (self.raw[byte_idx] >> bit_shift) & 0b11;
        SecPermission::from_bits(bits)
    }

    fn set(&mut self, secid: SecId, perm: SecPermission) {
        let byte_idx = (secid.0 / 4) as usize;
        let bit_shift = (secid.0 % 4) * 2;
        self.raw[byte_idx] &= !(0b11 << bit_shift);
        self.raw[byte_idx] |= (perm as u8) << bit_shift;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserSec(SecBitmap);

impl UserSec {
    pub fn empty() -> Self {
        UserSec(SecBitmap::empty())
    }
    pub(crate) fn from_raw(bytes: [u8; 64]) -> Self {
        UserSec(SecBitmap::from_raw(bytes))
    }
    pub fn as_raw(&self) -> &[u8; 64] {
        self.0.as_raw()
    }
    pub fn permission(&self, secid: SecId) -> SecPermission {
        self.0.get(secid)
    }
    pub fn mutate(
        &mut self,
        secid: SecId,
        perm: SecPermission,
        auth: &Authority,
    ) -> Result<(), &'static str> {
        if auth.can_mutate_s_bitmap() {
            self.0.set(secid, perm);
            Ok(())
        } else {
            Err("Unauthorized to mutate UserSec bitmap")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecSec(SecBitmap);

impl ExecSec {
    pub fn empty() -> Self {
        ExecSec(SecBitmap::empty())
    }
    pub(crate) fn from_raw(bytes: [u8; 64]) -> Self {
        ExecSec(SecBitmap::from_raw(bytes))
    }
    pub fn as_raw(&self) -> &[u8; 64] {
        self.0.as_raw()
    }
    pub fn permission(&self, secid: SecId) -> SecPermission {
        self.0.get(secid)
    }
    pub fn mutate(
        &mut self,
        secid: SecId,
        perm: SecPermission,
        auth: &Authority,
    ) -> Result<(), &'static str> {
        if auth.can_mutate_s_bitmap() {
            self.0.set(secid, perm);
            Ok(())
        } else {
            Err("Unauthorized to mutate ExecSec bitmap")
        }
    }
}

pub fn effective_permission(user_sec: &UserSec, exec_sec: &ExecSec, secid: SecId) -> SecPermission {
    cmp::min(user_sec.permission(secid), exec_sec.permission(secid))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationClass {
    Lookup,
    List,
    Search,
    Read,
    Write,
    CopySame,
    MoveSame,
    Remove,
    Admin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalDecision {
    Allow,
    Invisible,
    DenyNoData,
    SuppressNoMutation,
}

pub fn authorize_same_secid(
    op: OperationClass,
    user_sec: &UserSec,
    exec_sec: &ExecSec,
    resource_secid: SecId,
) -> InternalDecision {
    let eff = effective_permission(user_sec, exec_sec, resource_secid);
    match op {
        OperationClass::Lookup | OperationClass::List | OperationClass::Search => {
            if eff >= SecPermission::ReadOnly {
                InternalDecision::Allow
            } else {
                InternalDecision::Invisible
            }
        }
        OperationClass::Read => {
            if eff >= SecPermission::ReadOnly {
                InternalDecision::Allow
            } else {
                InternalDecision::DenyNoData
            }
        }
        OperationClass::Write
        | OperationClass::CopySame
        | OperationClass::MoveSame
        | OperationClass::Remove => {
            if eff >= SecPermission::ReadWrite {
                InternalDecision::Allow
            } else {
                InternalDecision::SuppressNoMutation
            }
        }
        OperationClass::Admin => {
            if eff == SecPermission::Admin {
                InternalDecision::Allow
            } else {
                InternalDecision::SuppressNoMutation
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossOperationClass {
    CrossCopy,
    CrossMove,
    Export,
    Import,
}

pub fn authorize_cross_secid(
    op: CrossOperationClass,
    user_sec: &UserSec,
    exec_sec: &ExecSec,
    source_secid: SecId,
    dest_secid: SecId,
) -> InternalDecision {
    let src_eff = effective_permission(user_sec, exec_sec, source_secid);
    let dst_eff = effective_permission(user_sec, exec_sec, dest_secid);

    let allowed = match op {
        CrossOperationClass::CrossCopy | CrossOperationClass::CrossMove => {
            src_eff == SecPermission::Admin && dst_eff == SecPermission::Admin
        }
        CrossOperationClass::Export => src_eff == SecPermission::Admin,
        CrossOperationClass::Import => dst_eff == SecPermission::Admin,
    };

    if allowed {
        InternalDecision::Allow
    } else {
        InternalDecision::SuppressNoMutation
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityKind {
    RootTopology,
    SysMaintenance,
    DevHardware,
    SecPolicy,
    UserManagement,
}

#[derive(Debug, Clone)]
pub struct Authority {
    kind: AuthorityKind,
}

impl Authority {
    pub fn kind(&self) -> AuthorityKind {
        self.kind
    }

    pub fn can_mutate_s_bitmap(&self) -> bool {
        matches!(self.kind, AuthorityKind::SecPolicy)
    }
}

pub struct EnforcementWrapper;

impl EnforcementWrapper {
    pub fn execute<F, R>(
        decision: InternalDecision,
        downstream_callback: F,
    ) -> Result<R, InternalDecision>
    where
        F: FnOnce() -> R,
    {
        if decision == InternalDecision::Allow {
            Ok(downstream_callback())
        } else {
            Err(decision)
        }
    }
}
