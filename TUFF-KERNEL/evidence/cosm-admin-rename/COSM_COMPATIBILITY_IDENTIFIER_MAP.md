# COSM Compatibility Identifier Review & Preservation Map

**Document ID**: `COSM-COMPATIBILITY-IDENTIFIER-MAP-01`  
**Work ID**: `COSM-ADMIN-RENAME-01`  
**Task**: `RN-05`  
**Authority**: `elementary-particles-Man`  
**Status**: APPROVED & ACTIVE  

---

## 1. Executive Summary & Policy

Under `COSM-ADMIN-RENAME-01`, all user-visible and organizational naming migrates from **TUFF** to **COSM** (COSMOS as order opposed to CHAOS).
However, according to strict deterministic baremetal and cryptographic integrity constraints:
- **No cryptographic domain changes by blind string replacement.**
- **No persistent disk magic or filesystem layout corruption.**
- **No UEFI handoff ABI or variable name breakage without migration contract.**
- **Preserve historical evidence and test log tokens.**

Every identifier in the codebase is categorized into either:
1. **MIGRATED (Branding/Organizational/User-Visible)**: Renamed to `COSM` / `Cosm` / `cosm`.
2. **RETAINED (Compatibility-Critical / Cryptographic / Persistent Format / Protocol / Historical Evidence)**: Explicitly frozen and documented below.

---

## 2. Compatibility-Critical Retained Identifiers

| Identifier Category | Exact Identifier / Byte Value | Location / Usage | Reason for Retention | Status |
|---|---|---|---|---|
| **USB Integrity Anchor Magic** | `SEALED!!` (8 bytes) | Disk sector `0x800` (LBA 2048) / `integrity.rs` | Hardware USB flash drive boot integrity signature. Changing byte value invalidates existing sealed physical media. | **RETAINED** |
| **Boot Handoff Magic ABI** | `0x54554646424F4F54` (`"TUFFBOOT"` in ASCII u64 LE) | `BootInfo.magic` (`src/boot/boot_info.rs`) | Canonical UEFI-to-Kernel 64-bit ABI contract. Dual-verified by bootloader and kernel runtime. | **RETAINED** |
| **Boot Handoff Signature** | `0x54554646` (`"TUFF"` in ASCII u32) | `BootHandoffSignature` | UEFI handoff protocol frame verification. Frozen across bootloader versions. | **RETAINED** |
| **USB Key Handoff Flag Mask** | `0x0000_0000_0000_0001` (`BOOT_HANDOFF_FLAG_USB_AUTHENTICATED`) | `src/security/storage_authority.rs` | Hardware USB security provenance token contract. Changing bits violates authority checks. | **RETAINED** |
| **CSE Domain Separator** | `"TUFF-CSE-STORAGE-V1"` / `"TUFF-CSE-FEISTEL-SEED"` | `tuff-cse-plus-TRUE` / cryptographic MAC | Salt / domain separator for key derivation and Feistel permutation rounds. Modifying changes all ciphertext decodings. | **RETAINED** |
| **UEFI Key Database Path** | `\TUFFkey.json` / `TUFFkey.json` | UEFI Volume root / `tuffboot` | File path checked on USB physical security keys. Retained for physical media backward compatibility (aliased with `\COSMkey.json`). | **RETAINED & ALIASED** |
| **UEFI Variable Namespace** | `TUFF-SEC-AUTH-VAR` | UEFI NVRAM runtime services | Persistent UEFI NVRAM variable storing platform boot trust state across reboots. | **RETAINED** |
| **FMC Object SECID & DataID** | `SECID(11)` (Admin) / `DataID` formatting | FMC storage headers | Storage security authorization boundary in V3 design. | **RETAINED** |
| **Historical Evidence Records** | `TUFF-KERNEL/evidence/` / `tuff-p0b2-*` / `TUFF-P0-C0` | Past commit trees and test artifacts | Immutable audit trail for previous roadmap milestones (P0 through P2). Never rewritten. | **RETAINED** |

---

## 3. Brand & Organizational Migrated Identifiers

| Previous Identifier | New Authoritative Identifier | Scope / Context |
|---|---|---|
| `TUFF-OS` | `COSM-OS` | Operating System primary name |
| `TUFF-OS-BAREMETAL` | `COSM-OS-BAREMETAL` | Baremetal kernel repository |
| `TUFF-KERNEL` | `COSM-KERNEL` | Kernel directory and crate naming |
| `BOOT-TUFF` | `BOOT-COSM` | Kernel output directory |
| `TUFFboot` | `COSMboot` | UEFI First-stage Bootloader |
| `TUFF-KAIRO` | `COSM-KAIRO` | Kairo runtime engine |
| `TUFF-DB` | `COSM-DB` | Database subsystem |
| `TUFF-PAL` | `COSM-PAL` | Platform Abstraction Layer |
| `TUFF-UTL` | `COSM-UTL` | Utility toolchain |
| `TUFF-Docs` | `COSM-Docs` | Documentation repository |
| `TUFF-Xwin` | `COSM-Xwin` | Windowing and display supervisor |
| `TUFF-BRG-ECO` | `COSM-BRG-ECO` | Bridge and ecosystem tools |
| `tuff-cse-plus` | `cosm-cse-plus` | Cryptographic Storage Engine repository |
| `tuff-cse-plus-TRUE` | `cosm-cse-plus-TRUE` | Private CSE implementation repository |
| `TUFF-CSE-WinFS` | `COSM-CSE-WinFS` | Windows filesystem integration |
| `TUFF-CSE-Mail` | `COSM-CSE-Mail` | Mail subsystem |
| `TUFF-Coder` | `COSM-Coder` | Developer toolchain |
| `TUFF-CVN` | `COSM-CVN` | Visual Network runtime |
| `TUFF-ID` | `COSM-ID` | Identity subsystem |
| `TUFF-Relay` | `COSM-Relay` | Network relay subsystem |
| `TUFF-` work ID prefix | `COSM-` | Future task tracking identifier prefix |

---

## 4. Verification & Audit Invariants

1. All future unit, contract, and QEMU tests must pass with retained compatibility identifiers.
2. In-place GitHub repository IDs must remain strictly identical (verified 22/22 matches).
3. No repository visibility changes permitted (verified 22/22 matches).
