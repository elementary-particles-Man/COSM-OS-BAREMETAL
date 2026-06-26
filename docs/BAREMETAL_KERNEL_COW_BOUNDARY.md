# BAREMETAL Page-Cache COW & Network-Admin Boundary Lock

This document outlines the security architecture design in TUFF-OS-BAREMETAL to systematically defend against the Linux page-cache Copy-on-Write (COW) executable poisoning vulnerability class (e.g., CVE-2026-46331 pedit COW, DirtyClone-style network packet clone, etc.) and establish strict Network-Admin Capability separation.

## 1. Vulnerability Class Analysis: Page-Cache-Only Poisoning

Traditional system integrity models rely on disk-level file hash checks (such as dm-verity) to assert executable authenticity. However, kernel memory management bugs—specifically within Copy-on-Write (COW) paths or cloned-buffer page-cache mappings—allow an unprivileged subject (e.g., with local `CAP_NET_ADMIN` in a user namespace) to mutate shared pages of cached binaries in memory without writing back to the underlying block storage device.

### The Attack Vector:
1. An attacker leverages namespaces (`USER_NS_CREATE`, `NET_NS_CREATE`) and `CAP_NET_ADMIN` to configure routing, traffic control, or packet filter utilities.
2. Exploiting a kernel out-of-bounds write or cloned-buffer tracking bug (such as `act_pedit` or `XFRM/IPsec` clone corruptions) targets page-cache-backed memory pages of privileged executables (e.g., `/usr/bin/su` or `/usr/bin/sudo`).
3. The cached copy of the privileged binary is mutated in-memory.
4. Subsequent executions of `su`/`sudo` execute poisoned code, resulting in local privilege escalation to root.

## 2. TUFF Security Principles & Trust Boundary

TUFF-OS-BAREMETAL establishes the following core principles to prevent local privilege escalation via page-cache executable mutations:

### Principle 1: OS Administrators are NOT TUFF Authority Roots
Sovereign TUFF operations and security decisions must bypass OS su/sudo trust. Linux root (`uid=0`) or sudo-equivalent status alone is treated as an observed state, not a sufficient source of trust.
- **TUFF Root of Trust** requires sealed, cryptographic TUFF authority (`TuffSealedAuthority`), completely independent of OS su/sudo.

### Principle 2: Cached Executables are Observed-Only
Privileged OS binary executions (such as `/usr/bin/su` or `sudo`) are treated as observed callee contexts (`PrivilegedOsBinaryObservedOnly`). They must never act as a grant source for TUFF sensitive operations.
- Constant `OS_SETUID_NOT_TUFF_AUTHORITY` enforces that setuid helpers cannot grant TUFF root credentials.
- All TUFF-sensitive operations require TUFF sealed role/scope validations.

### Principle 3: LoopbackOnly is a Destination Limit, NOT CAP_NET_ADMIN
`LoopbackOnly` is a target-only destination firewall configuration permitting connection to `127.0.0.1` and `::1`. It is strictly separated from kernel network-admin capabilities (`NetworkAdminCapability`).
- Normal users, developers, and AI agents configured with `LoopbackOnly` are denied all namespace creation (`USER_NS_CREATE`, `NET_NS_CREATE`), routing write, and interface mutation operations.
- `LoopbackOnly` is never an authority input for `CAP_NET_ADMIN` or namespace creation.

### Principle 4: AI Agent Parent-Chain Cap
If any parent process in the current execution chain contains `AI_AGENT`, the effective capability list is capped at the workspace scope. AI-derived processes are denied `NetworkAdminCapability` globally, regardless of the executable's setuid status.

### Principle 5: Scoped NetMgr Privileges
The `NetMgr` role is designed strictly for endpoint and network policy management, and holds no default `KernelAttackSurfaceOp` permissions.
- By default, `NetMgr` has no kernel attack surface capabilities (`CapNetAdmin`, namespace creation, XFRM/IPsec, tc pedit, netfilter, raw sockets, etc.).
- NetMgr can only perform network operations through explicit, scoped `NetworkAdminScoped` policy grants.
- Low-level kernel mutations such as `ModuleLoad`, `SysctlKernelWrite`, and `BpfLoadOrAttach` can never be granted to `NetMgr` via ordinary network policy grants; they are restricted strictly to `Root` sealed policies with `KernelRootOnly` grants.

---

## 3. Implemented Security API

All decision logic is implemented in `src/security/capability.rs` and compiled into the core `tuff-kernel` library:

### 1. TUFF-Sensitive Operations Guard
Checks if an action can be performed by verifying the trust source and bypassing page-cache-only trust:
```rust
pub fn decide_tuff_sensitive_operation_access(
    op: TuffSensitiveOperation,
    trust_source: TuffAuthorityRootOfTrust,
    page_cache_state: &OsPageCacheUntrustedBoundary,
) -> Result<(), &'static str>
```

### 2. Canonical Kernel Attack Surface Policy Guard
The canonical entry point for all kernel attack surface capability evaluations. It integrates subject role, parent chain, and explicit scoped policy capability checks:
```rust
pub fn decide_kernel_attack_surface_access(
    op: KernelAttackSurfaceOp,
    subject: ExecutionSubject,
    parent_chain: &[ExecutionSubject],
    policy: Option<&KernelCapabilityPolicyScope<'_>>,
) -> Result<(), &'static str>
```
All callers executing kernel attack surface modifications must route their requests through this function to guarantee unified canonical decisions.
