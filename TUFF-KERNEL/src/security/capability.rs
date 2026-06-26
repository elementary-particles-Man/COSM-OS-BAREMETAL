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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkMode {
    LoopbackOnly,
    FullAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelCapabilityGrantClass {
    NetworkAdminScoped,
    KernelRootOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelCapabilityGrant {
    pub subject: ExecutionSubject,
    pub allowed_op: KernelAttackSurfaceOp,
    pub grant_class: KernelCapabilityGrantClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelCapabilityPolicyScope<'a> {
    pub grants: &'a [KernelCapabilityGrant],
}

/// Canonical decision path for all kernel attack surface capability evaluations.
pub fn decide_kernel_attack_surface_access(
    op: KernelAttackSurfaceOp,
    subject: ExecutionSubject,
    parent_chain: &[ExecutionSubject],
    policy: Option<&KernelCapabilityPolicyScope<'_>>,
) -> Result<(), &'static str> {
    // 1. AI_AGENT in parent chain or callee must be blocked from all NetworkAdminCapabilities.
    if subject == ExecutionSubject::AiAgent {
        return Err("AI_AGENT is denied kernel network-admin capabilities by default");
    }
    for &parent_subject in parent_chain {
        if parent_subject == ExecutionSubject::AiAgent {
            return Err(
                "AI_AGENT in parent chain caps effective authority: NetworkAdminCapability denied",
            );
        }
    }

    // 2. Check explicit scoped policy grants first (highest priority).
    if let Some(policy_scope) = policy {
        for grant in policy_scope.grants {
            if grant.subject == subject && grant.allowed_op == op {
                match grant.grant_class {
                    KernelCapabilityGrantClass::NetworkAdminScoped => {
                        if subject == ExecutionSubject::NetMgr {
                            match op {
                                KernelAttackSurfaceOp::ModuleLoad
                                | KernelAttackSurfaceOp::SysctlKernelWrite
                                | KernelAttackSurfaceOp::BpfLoadOrAttach => {
                                    // NetMgr cannot receive ModuleLoad, SysctlKernelWrite, or BpfLoadOrAttach via ordinary network policy grant
                                    continue;
                                }
                                _ => return Ok(()),
                            }
                        }
                    }
                    KernelCapabilityGrantClass::KernelRootOnly => {
                        if subject == ExecutionSubject::Root {
                            return Ok(());
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback role rules:
    // NetMgr has no default KernelAttackSurfaceOp permissions.
    if subject == ExecutionSubject::NetMgr {
        return Err(
            "NetMgr denied kernel attack surface operations by default without explicit policy",
        );
    }

    // Root is denied by default unless explicit root-scoped policy is supplied.
    if subject == ExecutionSubject::Root {
        return Err("OS root/uid=0 denied kernel attack surface operations by default without explicit policy");
    }

    // Developer/devroot/others are default denied for all kernel attack surface ops.
    Err("Execution subject is denied network admin capabilities by default")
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
        let res = decide_kernel_attack_surface_access(op, subject, &[], None);
        assert!(res.is_err());
    }

    #[test]
    fn ai_agent_denied_userns_netns_xfrm_tc_netfilter() {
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
            let res = decide_kernel_attack_surface_access(op, ExecutionSubject::AiAgent, &[], None);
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
                let res = decide_kernel_attack_surface_access(op, subject, &[], None);
                assert!(res.is_err());
            }
        }
    }

    #[test]
    fn netmgr_may_hold_narrow_network_admin_policy() {
        // NetMgr without policy is denied CapNetAdmin by default
        let res = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::CapNetAdmin,
            ExecutionSubject::NetMgr,
            &[],
            None,
        );
        assert!(res.is_err());

        // NetMgr with explicit policy holds network admin privilege
        let grant = KernelCapabilityGrant {
            subject: ExecutionSubject::NetMgr,
            allowed_op: KernelAttackSurfaceOp::CapNetAdmin,
            grant_class: KernelCapabilityGrantClass::NetworkAdminScoped,
        };
        let policy = KernelCapabilityPolicyScope { grants: &[grant] };
        let res_with_policy = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::CapNetAdmin,
            ExecutionSubject::NetMgr,
            &[],
            Some(&policy),
        );
        assert!(res_with_policy.is_ok());

        // But NetMgr cannot modify TUFF sensitive operations / root policy
        let op = TuffSensitiveOperation::CsePolicyWrite;
        let trust_source = TuffAuthorityRootOfTrust::OsSuSudo;
        let page_cache_state = OsPageCacheUntrustedBoundary {
            is_page_cache_trusted: false,
        };
        let res_tuff = decide_tuff_sensitive_operation_access(op, trust_source, &page_cache_state);
        assert!(res_tuff.is_err());
    }

    #[test]
    fn loopback_only_does_not_imply_network_admin() {
        // LoopbackOnly is destination policy only
        let mode = NetworkMode::LoopbackOnly;
        assert_eq!(mode, NetworkMode::LoopbackOnly);

        let res = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::CapNetAdmin,
            ExecutionSubject::User,
            &[],
            None,
        );
        assert!(res.is_err());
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
        let res =
            decide_kernel_attack_surface_access(op, ExecutionSubject::Root, &parent_chain, None);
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

    // --- New Audited Tests ---

    #[test]
    fn netmgr_denied_module_load_sysctl_bpf_by_default() {
        let ops = [
            KernelAttackSurfaceOp::ModuleLoad,
            KernelAttackSurfaceOp::SysctlKernelWrite,
            KernelAttackSurfaceOp::BpfLoadOrAttach,
            KernelAttackSurfaceOp::UserNsCreate,
            KernelAttackSurfaceOp::NetNsCreate,
        ];
        for &op in &ops {
            let res = decide_kernel_attack_surface_access(op, ExecutionSubject::NetMgr, &[], None);
            assert!(res.is_err());
        }
    }

    #[test]
    fn netmgr_without_policy_denied_xfrm_netfilter_tc_raw_afpacket() {
        let ops = [
            KernelAttackSurfaceOp::XfrmIpsecConfig,
            KernelAttackSurfaceOp::NetfilterConfig,
            KernelAttackSurfaceOp::TcActPeditConfig,
            KernelAttackSurfaceOp::RawSocket,
            KernelAttackSurfaceOp::AfPacket,
            KernelAttackSurfaceOp::PrivilegedNetlinkRouteWrite,
        ];
        for &op in &ops {
            let res = decide_kernel_attack_surface_access(op, ExecutionSubject::NetMgr, &[], None);
            assert!(res.is_err());
        }
    }

    #[test]
    fn loopback_only_root_without_policy_does_not_get_kernel_admin() {
        let mode = NetworkMode::LoopbackOnly;
        assert_eq!(mode, NetworkMode::LoopbackOnly);

        let res = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::CapNetAdmin,
            ExecutionSubject::Root,
            &[],
            None,
        );
        assert!(res.is_err());
    }

    #[test]
    fn loopback_only_netmgr_without_policy_does_not_get_kernel_admin() {
        let mode = NetworkMode::LoopbackOnly;
        assert_eq!(mode, NetworkMode::LoopbackOnly);

        let res = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::ModuleLoad,
            ExecutionSubject::NetMgr,
            &[],
            None,
        );
        assert!(res.is_err());
    }

    #[test]
    fn canonical_decision_denies_devroot_tc_xfrm_netfilter_rawsocket_by_default() {
        let ops = [
            KernelAttackSurfaceOp::TcActPeditConfig,
            KernelAttackSurfaceOp::XfrmIpsecConfig,
            KernelAttackSurfaceOp::NetfilterConfig,
            KernelAttackSurfaceOp::RawSocket,
        ];
        for &op in &ops {
            let res = decide_kernel_attack_surface_access(op, ExecutionSubject::DevRoot, &[], None);
            assert!(res.is_err());
        }
    }

    #[test]
    fn ai_parent_chain_denies_even_when_callee_is_netmgr_or_root() {
        let parent_chain = [ExecutionSubject::AiAgent];
        let grant_netmgr = KernelCapabilityGrant {
            subject: ExecutionSubject::NetMgr,
            allowed_op: KernelAttackSurfaceOp::CapNetAdmin,
            grant_class: KernelCapabilityGrantClass::NetworkAdminScoped,
        };
        let policy_netmgr = KernelCapabilityPolicyScope {
            grants: &[grant_netmgr],
        };

        let res_netmgr = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::CapNetAdmin,
            ExecutionSubject::NetMgr,
            &parent_chain,
            Some(&policy_netmgr),
        );
        assert!(res_netmgr.is_err());

        let grant_root = KernelCapabilityGrant {
            subject: ExecutionSubject::Root,
            allowed_op: KernelAttackSurfaceOp::CapNetAdmin,
            grant_class: KernelCapabilityGrantClass::KernelRootOnly,
        };
        let policy_root = KernelCapabilityPolicyScope {
            grants: &[grant_root],
        };

        let res_root = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::CapNetAdmin,
            ExecutionSubject::Root,
            &parent_chain,
            Some(&policy_root),
        );
        assert!(res_root.is_err());
    }

    #[test]
    fn explicit_scoped_netmgr_policy_allows_only_declared_network_ops() {
        let grant = KernelCapabilityGrant {
            subject: ExecutionSubject::NetMgr,
            allowed_op: KernelAttackSurfaceOp::XfrmIpsecConfig,
            grant_class: KernelCapabilityGrantClass::NetworkAdminScoped,
        };
        let policy = KernelCapabilityPolicyScope { grants: &[grant] };

        // Allowed with explicit policy
        let res = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::XfrmIpsecConfig,
            ExecutionSubject::NetMgr,
            &[],
            Some(&policy),
        );
        assert!(res.is_ok());

        // Still denied for other undeclared ops
        let res_other = decide_kernel_attack_surface_access(
            KernelAttackSurfaceOp::NetfilterConfig,
            ExecutionSubject::NetMgr,
            &[],
            Some(&policy),
        );
        assert!(res_other.is_err());
    }

    #[test]
    fn netmgr_policy_cannot_grant_module_load_sysctl_bpf() {
        let ops = [
            KernelAttackSurfaceOp::ModuleLoad,
            KernelAttackSurfaceOp::SysctlKernelWrite,
            KernelAttackSurfaceOp::BpfLoadOrAttach,
        ];
        for &op in &ops {
            let grant = KernelCapabilityGrant {
                subject: ExecutionSubject::NetMgr,
                allowed_op: op,
                grant_class: KernelCapabilityGrantClass::NetworkAdminScoped,
            };
            let policy = KernelCapabilityPolicyScope { grants: &[grant] };
            let res = decide_kernel_attack_surface_access(
                op,
                ExecutionSubject::NetMgr,
                &[],
                Some(&policy),
            );
            assert!(res.is_err());
        }
    }
}
