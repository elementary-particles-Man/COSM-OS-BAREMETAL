#[derive(Debug, PartialEq, Eq)]
pub struct KernelArtifactIdentity {
    pub build_name: &'static str,
    pub build_revision: &'static str,
    pub boot_chain_trusted: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FaultPolicy {
    HaltAndLog,
    HaltSilent,
}

pub fn default_fault_policy() -> FaultPolicy {
    FaultPolicy::HaltAndLog
}

// Required change: authority_boundary
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuffSensitiveOperation {
    RootAssume,
    RoleAssignment,
    FmcAuthorityWrite,
    FicConfidentialIdWrite,
    CsePolicyWrite,
    KeyCseExport,
    KeyCseRestore,
    RetentionChange,
    BackupDeletion,
    AuditSealing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuffAuthorityRootOfTrust {
    TuffSealedAuthority, // TUFF sealed authority token/key
    OsSuSudo,            // Linux root uid=0, su/sudo
    Unprivileged,        // Unprivileged user
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsPageCacheUntrustedBoundary {
    pub is_page_cache_trusted: bool,
}

pub fn decide_tuff_sensitive_operation_access(
    _op: TuffSensitiveOperation,
    trust_source: TuffAuthorityRootOfTrust,
    page_cache_state: &OsPageCacheUntrustedBoundary,
) -> Result<(), &'static str> {
    // Page-cache-only executable mutation must not affect TUFF authority decisions.
    // If the system privileged executable (su/sudo/setuid) is participating,
    // we only observe but do not grant TUFF authority.
    if !page_cache_state.is_page_cache_trusted && trust_source == TuffAuthorityRootOfTrust::OsSuSudo
    {
        return Err("OS su/sudo / uid=0 alone is not a sufficient TUFF authority source due to untrusted OS page-cache boundary");
    }

    match trust_source {
        TuffAuthorityRootOfTrust::TuffSealedAuthority => Ok(()),
        _ => Err("Operation requires TUFF sealed authority, not Linux root/sudo alone"),
    }
}

// Required change: kernel_attack_surface_policy
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelAttackSurfaceOp {
    CapNetAdmin,
    UserNsCreate,
    NetNsCreate,
    XfrmIpsecConfig,
    NetfilterConfig,
    TcActPeditConfig,
    RawSocket,
    AfPacket,
    PrivilegedNetlinkRouteWrite,
    BpfLoadOrAttach,
    ModuleLoad,
    SysctlKernelWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionSubject {
    AiAgent,
    Developer,
    DevRoot,
    AppOwner,
    ProjectOwner,
    User,
    Root,
    NetMgr,
}

pub const OS_SETUID_NOT_TUFF_AUTHORITY: &str = "OS_SETUID_NOT_TUFF_AUTHORITY";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivilegedOsBinaryObservedOnly {
    pub binary_path: &'static str,
    pub is_setuid: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachedBinaryTrustBoundary {
    pub observed_binary: PrivilegedOsBinaryObservedOnly,
}

pub fn decide_kernel_attack_surface_access(
    op: KernelAttackSurfaceOp,
    subject: ExecutionSubject,
    loopback_only: bool,
) -> Result<(), &'static str> {
    // LoopbackOnly permits loopback destination access but does not grant CAP_NET_ADMIN or other network admin capabilities.
    if loopback_only && matches!(op, KernelAttackSurfaceOp::CapNetAdmin) {
        return Err("LoopbackOnly is a destination limit, not a CAP_NET_ADMIN permission");
    }

    // Default deny for AI_AGENT, DEVELOPER, DEVROOT, APP_OWNER, PROJECT_OWNER, and normal USER.
    match subject {
        ExecutionSubject::AiAgent
        | ExecutionSubject::Developer
        | ExecutionSubject::DevRoot
        | ExecutionSubject::AppOwner
        | ExecutionSubject::ProjectOwner
        | ExecutionSubject::User => {
            return Err("Execution subject is denied network admin capabilities by default");
        }
        ExecutionSubject::Root | ExecutionSubject::NetMgr => {
            // Allow ROOT and NETMGR to hold or delegate NetworkAdminCapability within scope.
            Ok(())
        }
    }
}

// Required change: ai_dev_execution_boundary
pub fn cap_effective_authority_for_ai_chain(
    parent_chain: &[ExecutionSubject],
    op: KernelAttackSurfaceOp,
) -> Result<(), &'static str> {
    // If parent chain contains AI_AGENT, cap effective authority and deny NetworkAdminCapability.
    for &subject in parent_chain {
        if subject == ExecutionSubject::AiAgent {
            return Err(
                "AI_AGENT in parent chain caps effective authority: NetworkAdminCapability denied",
            );
        }
    }

    // Developer/devroot execution must also default-deny user namespace and network namespace creation
    // unless ROOT/NETMGR explicitly grants a narrow policy exception.
    for &subject in parent_chain {
        if subject == ExecutionSubject::Developer || subject == ExecutionSubject::DevRoot {
            if matches!(
                op,
                KernelAttackSurfaceOp::UserNsCreate | KernelAttackSurfaceOp::NetNsCreate
            ) {
                return Err(
                    "Developer/devroot execution denied user/network namespace creation by default",
                );
            }
        }
    }

    Ok(())
}

// Required change: endpoint_and_network_policy
pub struct EndpointAllowlist {
    pub allowed_endpoints: &'static [&'static str],
}

pub struct LocalModelApplianceAllowlist {
    pub endpoints: EndpointAllowlist,
}

pub fn verify_endpoint_access_does_not_grant_net_admin(
    _allowlist: &LocalModelApplianceAllowlist,
    op: KernelAttackSurfaceOp,
) -> Result<(), &'static str> {
    // Endpoint allowlist connection permission does not grant CAP_NET_ADMIN or other network admin permissions.
    match op {
        KernelAttackSurfaceOp::CapNetAdmin
        | KernelAttackSurfaceOp::UserNsCreate
        | KernelAttackSurfaceOp::NetNsCreate
        | KernelAttackSurfaceOp::XfrmIpsecConfig
        | KernelAttackSurfaceOp::NetfilterConfig
        | KernelAttackSurfaceOp::TcActPeditConfig
        | KernelAttackSurfaceOp::RawSocket
        | KernelAttackSurfaceOp::AfPacket
        | KernelAttackSurfaceOp::PrivilegedNetlinkRouteWrite
        | KernelAttackSurfaceOp::BpfLoadOrAttach
        | KernelAttackSurfaceOp::ModuleLoad
        | KernelAttackSurfaceOp::SysctlKernelWrite => Err(
            "Endpoint allowlist connection permission does not grant network admin capabilities",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_root_is_not_tuff_root() {
        let op = TuffSensitiveOperation::RootAssume;
        let trust_source = TuffAuthorityRootOfTrust::OsSuSudo;
        let page_cache_state = OsPageCacheUntrustedBoundary {
            is_page_cache_trusted: false,
        };
        let res = decide_tuff_sensitive_operation_access(op, trust_source, &page_cache_state);
        assert!(res.is_err());
        assert_eq!(
            res.err(),
            Some("OS su/sudo / uid=0 alone is not a sufficient TUFF authority source due to untrusted OS page-cache boundary")
        );
    }

    #[test]
    fn su_sudo_setuid_binary_not_authority_source() {
        let observed_binary = PrivilegedOsBinaryObservedOnly {
            binary_path: "/usr/bin/sudo",
            is_setuid: true,
        };
        let trust_boundary = CachedBinaryTrustBoundary { observed_binary };
        // Verify identity is observed but does not grant root authority
        assert_eq!(trust_boundary.observed_binary.binary_path, "/usr/bin/sudo");
        assert!(trust_boundary.observed_binary.is_setuid);

        let op = TuffSensitiveOperation::FmcAuthorityWrite;
        let trust_source = TuffAuthorityRootOfTrust::OsSuSudo;
        let page_cache_state = OsPageCacheUntrustedBoundary {
            is_page_cache_trusted: false,
        };
        let res = decide_tuff_sensitive_operation_access(op, trust_source, &page_cache_state);
        assert!(res.is_err());
    }

    #[test]
    fn ai_agent_denied_cap_net_admin() {
        let op = KernelAttackSurfaceOp::CapNetAdmin;
        let subject = ExecutionSubject::AiAgent;
        let loopback_only = true;
        let res = decide_kernel_attack_surface_access(op, subject, loopback_only);
        assert!(res.is_err());
    }

    #[test]
    fn ai_agent_denied_userns_netns_xfrm_tc_netfilter() {
        let subjects = [ExecutionSubject::AiAgent];
        let ops = [
            KernelAttackSurfaceOp::UserNsCreate,
            KernelAttackSurfaceOp::NetNsCreate,
            KernelAttackSurfaceOp::XfrmIpsecConfig,
            KernelAttackSurfaceOp::TcActPeditConfig,
            KernelAttackSurfaceOp::NetfilterConfig,
            KernelAttackSurfaceOp::RawSocket,
            KernelAttackSurfaceOp::AfPacket,
            KernelAttackSurfaceOp::PrivilegedNetlinkRouteWrite,
        ];
        for &op in &ops {
            let res = cap_effective_authority_for_ai_chain(&subjects, op);
            assert!(res.is_err());
        }
    }

    #[test]
    fn developer_denied_kernel_network_admin_by_default() {
        let dev_subjects = [ExecutionSubject::Developer, ExecutionSubject::DevRoot];
        let ops = [
            KernelAttackSurfaceOp::CapNetAdmin,
            KernelAttackSurfaceOp::UserNsCreate,
            KernelAttackSurfaceOp::NetNsCreate,
        ];
        for &subject in &dev_subjects {
            for &op in &ops {
                let res = decide_kernel_attack_surface_access(op, subject, false);
                assert!(res.is_err());
            }
        }
    }

    #[test]
    fn netmgr_may_hold_narrow_network_admin_policy() {
        // NETMGR holds network admin privilege
        let res = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::CapNetAdmin,
            ExecutionSubject::NetMgr,
            false,
        );
        assert!(res.is_ok());

        // But NETMGR cannot modify TUFF sensitive operations / root policy
        let op = TuffSensitiveOperation::CsePolicyWrite;
        let trust_source = TuffAuthorityRootOfTrust::OsSuSudo; // Or even standard user/su
        let page_cache_state = OsPageCacheUntrustedBoundary {
            is_page_cache_trusted: false,
        };
        let res_tuff = decide_tuff_sensitive_operation_access(op, trust_source, &page_cache_state);
        assert!(res_tuff.is_err());
    }

    #[test]
    fn loopback_only_does_not_imply_network_admin() {
        let op = KernelAttackSurfaceOp::CapNetAdmin;
        let subject = ExecutionSubject::User;
        let loopback_only = true;
        let res = decide_kernel_attack_surface_access(op, subject, loopback_only);
        assert!(res.is_err());
        assert_eq!(
            res.err(),
            Some("LoopbackOnly is a destination limit, not a CAP_NET_ADMIN permission")
        );
    }

    #[test]
    fn ssh_endpoint_allowlist_does_not_imply_network_admin() {
        let allowlist = LocalModelApplianceAllowlist {
            endpoints: EndpointAllowlist {
                allowed_endpoints: &["192.168.1.100:22"],
            },
        };
        let res = verify_endpoint_access_does_not_grant_net_admin(
            &allowlist,
            KernelAttackSurfaceOp::CapNetAdmin,
        );
        assert!(res.is_err());
    }

    #[test]
    fn ai_parent_chain_caps_callee_authority() {
        let parent_chain = [ExecutionSubject::Developer, ExecutionSubject::AiAgent];
        let op = KernelAttackSurfaceOp::CapNetAdmin;
        let res = cap_effective_authority_for_ai_chain(&parent_chain, op);
        assert!(res.is_err());
        assert_eq!(
            res.err(),
            Some(
                "AI_AGENT in parent chain caps effective authority: NetworkAdminCapability denied"
            )
        );
    }

    #[test]
    fn keycse_export_requires_tuff_authority_not_os_root() {
        let op = TuffSensitiveOperation::KeyCseExport;
        let trust_source = TuffAuthorityRootOfTrust::OsSuSudo;
        let page_cache_state = OsPageCacheUntrustedBoundary {
            is_page_cache_trusted: false,
        };
        let res = decide_tuff_sensitive_operation_access(op, trust_source, &page_cache_state);
        assert!(res.is_err());

        let trust_source_sealed = TuffAuthorityRootOfTrust::TuffSealedAuthority;
        let res_sealed =
            decide_tuff_sensitive_operation_access(op, trust_source_sealed, &page_cache_state);
        assert!(res_sealed.is_ok());
    }
}
