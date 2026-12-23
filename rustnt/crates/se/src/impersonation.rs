use super::{
    nt_access_check, AccessMask, GenericMapping, RevokeCoordinator, SecurityDescriptor, Token,
};
use rustnt_abi::{NtStatus, STATUS_ACCESS_DENIED, STATUS_OBJECT_NAME_NOT_FOUND};
use rustnt_pal::{ObjectCheckResult, ObjectOpenMode, Pal, SubjectRef};

#[derive(Clone, Debug)]
pub struct ImpersonationContext {
    pub process_token: Token,
    pub thread_token: Option<Token>,
}

impl ImpersonationContext {
    pub fn new(process_token: Token) -> Self {
        Self {
            process_token,
            thread_token: None,
        }
    }

    pub fn set_impersonation(&mut self, token: Token) -> Result<(), NtStatus> {
        if token.impersonation_level.is_none() {
            return Err(STATUS_ACCESS_DENIED);
        }
        // Invariant I3: impersonation MUST NOT increase COSM effective authority.
        if token.effective_cosm_sec() > self.process_token.effective_cosm_sec() {
            return Err(STATUS_ACCESS_DENIED);
        }
        self.thread_token = Some(token);
        Ok(())
    }

    pub fn revert_to_self(&mut self) {
        self.thread_token = None;
    }

    pub fn active_token(&self) -> &Token {
        self.thread_token.as_ref().unwrap_or(&self.process_token)
    }

    pub fn is_impersonating(&self) -> bool {
        self.thread_token.is_some()
    }

    pub fn has_privilege(&self, privilege_id: u32) -> bool {
        self.active_token().privileges.contains(&privilege_id)
    }
}

pub struct AuthCheckRequest<'a> {
    pub namespace_hash: u64,
    pub subject: SubjectRef,
    pub mode: ObjectOpenMode,
    pub ctx: &'a ImpersonationContext,
    pub sd: &'a SecurityDescriptor,
    pub desired: AccessMask,
    pub mapping: &'a GenericMapping,
    pub cap_epoch: u64,
    pub revoke: &'a RevokeCoordinator,
}

pub fn cosm_authorized_access_check_effective(
    pal: &dyn Pal,
    req: &AuthCheckRequest<'_>,
) -> Result<AccessMask, NtStatus> {
    // Capability staleness is checked FIRST, before any COSM or NT evaluation.
    if req.revoke.is_capability_stale(req.cap_epoch) {
        return Err(STATUS_ACCESS_DENIED);
    }

    // COSM ALWAYS overrides NT impersonation & privileges.
    match pal.object_check(req.namespace_hash, req.subject, req.mode) {
        ObjectCheckResult::Invisible => Err(STATUS_OBJECT_NAME_NOT_FOUND),
        ObjectCheckResult::Denied => Err(STATUS_ACCESS_DENIED),
        ObjectCheckResult::Allowed => {
            nt_access_check(req.ctx.active_token(), req.sd, req.desired, req.mapping)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sid;
    use alloc::collections::BTreeSet;
    use alloc::vec::Vec;
    use rustnt_pal::MockPal;
    use rustnt_pal::ResourceRef;

    fn make_token(cosm_sec: u32, privileges: Vec<u32>, impersonation: bool) -> Token {
        Token {
            user: Sid::user(1000),
            groups: Vec::new(),
            privileges: privileges.into_iter().collect::<BTreeSet<u32>>(),
            exec_epoch: 0,
            cosm_user_sec: cosm_sec,
            cosm_exec_sec: cosm_sec,
            impersonation_level: if impersonation { Some(2) } else { None },
        }
    }

    fn make_request<'a>(
        ctx: &'a ImpersonationContext,
        sd: &'a SecurityDescriptor,
        mapping: &'a GenericMapping,
        revoke: &'a RevokeCoordinator,
        cap_epoch: u64,
    ) -> AuthCheckRequest<'a> {
        AuthCheckRequest {
            namespace_hash: 0x1234,
            subject: SubjectRef {
                task: ResourceRef {
                    slot: 0,
                    generation: 0,
                },
                exec_epoch: 0,
            },
            mode: ObjectOpenMode::Read,
            ctx,
            sd,
            desired: 0x1,
            mapping,
            cap_epoch,
            revoke,
        }
    }

    fn make_sd() -> SecurityDescriptor {
        SecurityDescriptor {
            owner: Sid::user(1000),
            dacl: Vec::new(),
        }
    }

    fn make_mapping() -> GenericMapping {
        GenericMapping {
            generic_read: 1,
            generic_write: 2,
            generic_execute: 4,
            generic_all: 7,
        }
    }

    #[test]
    fn thread_token_selected_and_revert_to_self() {
        let process = make_token(1, alloc::vec![10], false);
        let mut ctx = ImpersonationContext::new(process.clone());
        assert!(!ctx.is_impersonating());
        assert_eq!(ctx.active_token().cosm_exec_sec, 1);

        let thread = make_token(1, alloc::vec![20], true);
        ctx.set_impersonation(thread).unwrap();
        assert!(ctx.is_impersonating());
        assert_eq!(ctx.active_token().cosm_exec_sec, 1);
        assert!(ctx.has_privilege(20));
        assert!(!ctx.has_privilege(10));

        ctx.revert_to_self();
        assert!(!ctx.is_impersonating());
        assert!(ctx.has_privilege(10));
        assert!(!ctx.has_privilege(20));
    }

    #[test]
    fn impersonation_cannot_escalate_cosm_sec() {
        let process = make_token(1, alloc::vec![], false);
        let mut ctx = ImpersonationContext::new(process);
        // I3: higher COSM effective authority must be rejected.
        let escalated = make_token(2, alloc::vec![], true);
        assert_eq!(ctx.set_impersonation(escalated), Err(STATUS_ACCESS_DENIED));
        assert!(!ctx.is_impersonating());

        // Equal authority is allowed.
        let equal = make_token(1, alloc::vec![], true);
        assert!(ctx.set_impersonation(equal).is_ok());
        assert!(ctx.is_impersonating());

        // Non-impersonation tokens are rejected.
        let mut ctx2 = ImpersonationContext::new(make_token(1, alloc::vec![], false));
        assert_eq!(
            ctx2.set_impersonation(make_token(1, alloc::vec![], false)),
            Err(STATUS_ACCESS_DENIED)
        );
    }

    #[test]
    fn impersonation_and_nt_privilege_cannot_bypass_cosm_denied() {
        let process = make_token(1, alloc::vec![99], false);
        let mut ctx = ImpersonationContext::new(process);
        ctx.set_impersonation(make_token(1, alloc::vec![99], true))
            .unwrap();
        assert!(ctx.has_privilege(99));

        let sd = make_sd();
        let mapping = make_mapping();
        let revoke = RevokeCoordinator::new(0);
        let req = make_request(&ctx, &sd, &mapping, &revoke, 0);

        let mut pal = MockPal::new();
        pal.deny_namespace(0x1234);
        assert_eq!(
            cosm_authorized_access_check_effective(&pal, &req),
            Err(STATUS_ACCESS_DENIED)
        );
    }

    #[test]
    fn stale_capability_during_revoke_rejected() {
        let ctx = ImpersonationContext::new(make_token(1, alloc::vec![], false));
        let sd = make_sd();
        let mapping = make_mapping();
        let revoke = RevokeCoordinator::new(0);

        let req = make_request(&ctx, &sd, &mapping, &revoke, 42);
        let pal = MockPal::new();
        assert_eq!(
            cosm_authorized_access_check_effective(&pal, &req),
            Err(STATUS_ACCESS_DENIED)
        );
    }

    #[test]
    fn privilege_check_follows_active_token() {
        let process = make_token(1, alloc::vec![1, 2], false);
        let mut ctx = ImpersonationContext::new(process);
        assert!(ctx.has_privilege(1));
        assert!(!ctx.has_privilege(3));

        ctx.set_impersonation(make_token(1, alloc::vec![3], true))
            .unwrap();
        assert!(!ctx.has_privilege(1));
        assert!(ctx.has_privilege(3));

        ctx.revert_to_self();
        assert!(ctx.has_privilege(1));
        assert!(!ctx.has_privilege(3));
    }
}
