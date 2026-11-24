# C2 Physical Device & Block I/O Contract Ready For Approval

**Status**: READY_FOR_APPROVAL (V3 Roadmap Phase P2 / Unit C2)  
**Task ID**: `TUFF-P2-C2-DEVICE-INTEGRATION`  
**Target Architecture**: TUFF-OS-BAREMETAL x86_64 Native Kernel  
**Supersedes**: `C2_PHYSICAL_DEVICE_CONTRACT_PROPOSAL.md`  
**Reference Implementations**:  
- `TUFF-KERNEL/src/security/storage_authority.rs` (`AuthenticatedStorageContext`, `CseStorageAuthorityGate`)
- `TUFF-KERNEL/src/storage/cse_storage_bridge.rs` (`CseStorageBridge`)
- `TUFF-KERNEL/src/storage/physical_rw_queue.rs` (`PhysicalRwQueue`, `PhysicalIoError::ReplicatedRequires3nDispatcher`)
- `TUFF-KERNEL/src/storage/replica_3n.rs` (`Replica3nWriter`, `Replica3nDispatcher`)
- `crates/tuff-cse-core/src/cse/storage_effective_mk.rs` (`StorageEffectiveMkBindingV1`)

---

## 1. Executive Summary & Design Scope

In TUFF-OS V3 Phase P2 / Unit C2, storage architecture establishes strict boundaries between logical authority, cryptographic gating, physical 3N replica persistence, and concrete device driver execution.

This document serves as the formal specification ready for architectural approval. It codifies:
1. Canonical Logical Block Addressing (4096-byte unit) vs Physical Sector Addressing (512-byte unit) geometry conversion with strict bounds checking.
2. The strict cryptographic boundary requiring UEFI USB key authentication before issuing any CSE or media operations (Defect D1 resolution).
3. The absolute prohibition of single-device completion of replicated (3N) requests (Defect D2 resolution).
4. Physical I/O execution invariants (`Write -> Byte Count Verify -> Flush Barrier -> Readback -> Byte Compare`).
5. Complete separation between QEMU test transport harnesses and production hardware driver adoption, establishing an explicit approval gate before live host device attachment.

---

## 2. Cryptographic Boundary & Authority Origin (Defect D1 Closed)

### 2.1 Authority Origin in Stage 1 UEFI Bootloader
- The native kernel does not communicate directly with USB hardware controllers during early initialization.
- USB key authentication occurs strictly in the Stage 1 UEFI Bootloader:
  1. Bootloader detects and parses `TUFFkey.json` from the physical USB key.
  2. Bootloader unseals and verifies the KEC key bundle, authenticating `owner_mk`, `tk`, and `pk`.
  3. Bootloader commits validated flags to `TuffHandoffBlockV1` in UEFI runtime variables:
     - `TUFF_HANDOFF_FLAG_TUFFKEY_LOADED` (Bit 0)
     - `TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED` (Bit 1)
     - `TUFF_HANDOFF_FLAG_KEY_TRIPLET_VERIFIED` (Bit 6)
  4. Bootloader sets `BOOT_HANDOFF_REQUIRED_FLAGS` in `BootInfo` passed to `_start`.
  5. Raw secret key material is never exposed across the unauthenticated boundary into `BootInfo`.

### 2.2 Kernel Storage Authority Gate & Context Isolation
- Kernel enforces `AuthenticatedStorageContext`:
  - `AuthenticatedStorageContext::from_handoff_flags(flags)`:
    * Returns `Armed` if and only if all three flags (`TUFFKEY_LOADED | KEY_BUNDLE_MATCHED | KEY_TRIPLET_VERIFIED`) are set.
    * Returns `Inert` if any flag is missing or zero.
  - Fail-Closed Enforcement:
    * `CseStorageBridge::enqueue_write`, `read_decode`, and `enqueue_encoded` require `&AuthenticatedStorageContext`.
    * If `!auth_ctx.is_armed()`, requests fail immediately with `CseStorageError::AuthorityDenied(StorageAuthorityError::AuthenticationRequired)`.
    * **Zero Side Effects**: When unauthenticated, 0 provider calls are issued and 0 media operations (reads or writes) are executed.

---

## 3. Physical 3N Replica Contract & Pipeline Guard (Defect D2 Closed)

### 3.1 Prohibition of Single-Device 3N Processing
- In `PhysicalRwQueue::process_next_with_device`:
  - Any request with `PlacementCondition::Replicated` is strictly rejected with `PhysicalIoError::ReplicatedRequires3nDispatcher`.
  - No writes, flushes, or reads are dispatched to the single device.
  - The request remains pending in queue and `completed` remains `false`.
  - A single physical device cannot satisfy or partially satisfy a 3N replicated write.

### 3.2 3/3 Independent Physical Quorum
- `Replica3nWriter` and `Replica3nDispatcher` enforce:
  - Exactly 3 physically distinct devices (`replica0.loc != replica1.loc`, `replica0.loc != replica2.loc`, `replica1.loc != replica2.loc`).
  - Quorum is strictly 3/3. If any device fails during write, flush, or byte verification, the entire operation fails closed (`completed = false`).
  - Physical completion does NOT equal logical publication (FMC/TOD publication is decoupled and guarded by Phase P5 contracts).

### 3.3 Strict Five-Stage Physical I/O Pipeline
Every individual physical replica write must execute:
1. **Write**: Dispatch payload to device at target physical LBA.
2. **Byte Count Verification**: Assert `written_bytes == payload.len()`.
3. **Flush Barrier**: Issue hardware cache flush (`VIRTIO_BLK_T_FLUSH` / NVMe Flush) to guarantee persistence to non-volatile media.
4. **Readback**: Read back the written byte range from the device into an isolated verification buffer.
5. **Byte Compare**: Byte-for-byte compare readback buffer against the original payload.
6. **Mark Completed**: Only if comparison matches exactly, set `completed = true`.

---

## 4. Geometry Conversion & Memory Contracts

### 4.1 Canonical LBA to Physical Sector Addressing
- Canonical Unit: 4096 bytes (aligned with `StorageEffectiveMkBindingV1` HKDF domain).
- Physical Sector: 512 bytes (standard legacy block size) or 4096 bytes (native advanced format).
- Geometry Conversion Formula:
  $$\text{phys\_lba} = \text{canonical\_lba} \times \left(\frac{4096}{\text{sector\_size}}\right)$$
  For standard 512-byte sectors:
  $$\text{phys\_lba} = \text{canonical\_lba} \times 8$$
- Bounds & Overflow Checking:
  - Multiplication must use checked arithmetic (`checked_mul(8)`).
  - Calculated `phys_lba + sectors_per_block` must not exceed `device.capacity_sectors()`.
  - Rejection code: `PhysicalIoError::OutOfBounds` or `PhysicalIoError::InvalidGeometry`.

### 4.2 Memory Allocation & DMA Safety
- Buffers supplied to Block I/O DMA engines must originate from identity-mapped kernel frames allocated via `FrameAllocator`.
- Stack buffers must never be passed to bus-mastering hardware DMA engines.
- DMA bounce buffers must reside in non-executable (NX) pages to prevent code-injection attack vectors.

---

## 5. Separation: QEMU Test Transport vs Production Hardware Driver

### 5.1 QEMU Test Transport Specification
For continuous integration, regression testing, and verification harnesses:
- **3 Dedicated Scratch Images**:
  ```bash
  qemu-img create -f raw /tmp/3n-dev0.raw 64M
  qemu-img create -f raw /tmp/3n-dev1.raw 64M
  qemu-img create -f raw /tmp/3n-dev2.raw 64M
  ```
- **QEMU Attachment Arguments**:
  ```bash
  -drive file=/tmp/3n-dev0.raw,format=raw,if=none,id=drive0 \
  -device virtio-blk-pci,drive=drive0,bus=pci.0,addr=0x4 \
  -drive file=/tmp/3n-dev1.raw,format=raw,if=none,id=drive1 \
  -device virtio-blk-pci,drive=drive1,bus=pci.0,addr=0x5 \
  -drive file=/tmp/3n-dev2.raw,format=raw,if=none,id=drive2 \
  -device virtio-blk-pci,drive=drive2,bus=pci.0,addr=0x6
  ```
- Harness tests execute against these isolated scratch files and clean them up upon process exit. Host disks are untouched.

### 5.2 Production Hardware Driver Adoption Policy
- **STATUS: BLOCKED_BY_DESIGN_CONTRACT (Pending Formal Architecture Review)**.
- Attaching baremetal storage drivers (NVMe / AHCI / Baremetal VirtIO) directly to live physical disks without sandboxing is strictly prohibited until:
  1. The Physical Device Contract in this document is formally signed off.
  2. Device partition tables and GUID reservation schemas are ratified.
  3. Emergency media recovery and fail-safe unbind routines are certified.

---

## 6. Verification Matrix

| Test Suite / Target | Invariant Verified | Status |
|---|---|---|
| `tests/cse_storage_bridge.rs` (8 tests) | Defect D1: Fail-closed on unauthenticated/inert; 0 provider calls; 0 media operations | PASS |
| `tests/physical_rw_queue_3n.rs` (8 tests) | Defect D2: `PlacementCondition::Replicated` rejected by single device; 3/3 quorum required | PASS |
| `tests/usb_storage_authority.rs` (4 tests) | UEFI handoff flag parsing; armed vs inert transitions | PASS |
| `tests/physical_rw_queue_dispatch.rs` (10 tests) | 5-stage write-flush-readback-compare pipeline; single-device local queue operations | PASS |
| Legacy Suites (12 suites, 148 tests) | S/J/N authority, generation +1, memory, paging, timer, executor regression preservation | PASS |
| Total Regressions (16 suites) | 178 unit & integration test cases | PASS (178/178) |
| Native Boot Probes | QEMU ELF native boot at 512MiB and 8GiB | PASS |
