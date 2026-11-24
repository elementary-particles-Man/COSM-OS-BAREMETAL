# C2 Physical Device & Block I/O Contract Proposal

**Status**: PROPOSED (V3 Roadmap Phase P2 / Unit C2)  
**Target Architecture**: TUFF-OS-BAREMETAL x86_64 Native Kernel  
**Reference Implementations**:  
- `TUFF-KERNEL/src/storage/physical_rw_queue.rs`
- `TUFF-KERNEL/src/storage/replica_3n.rs`
- `TUFF-KERNEL/src/storage/cse_storage_bridge.rs`
- `crates/tuff-cse-core/src/cse/storage_effective_mk.rs` (`StorageEffectiveMkBindingV1`)

---

## 1. Executive Summary & Design Scope

In TUFF-OS V3 Phase P2 / C2, the storage architecture transitions from logical abstraction to verified physical I/O execution. This document formally defines the **Physical Device Contract**, resolving the boundaries between:
1. Canonical Logical Block Addressing (LBA) and Physical 3N Replica Geometry.
2. UEFI USB Authentication and Kernel CSE Storage Key Derivation.
3. Physical I/O Dispatch (`Write -> Full Count -> Flush Barrier -> Readback -> Byte Compare`).
4. Physical Quorum (3/3 independent verified replica completions required for `PlacementCondition::Replicated`).
5. Hardware Driver Realization (VirtIO-Blk PCI vs NVMe vs AHCI) and Memory Management (DMA bounce buffer).

---

## 2. Canonical Addressing vs. Physical 3N Replica Geometry

### 2.1 LBA Mapping Invariant
In `StorageEffectiveMkBindingV1`, the field `lba: u64` is encoded directly into the HKDF context domain:
```
Domain: "TUFF-CSE-STORAGE-EFFECTIVE-MK-V1\0" (33 bytes)
Version: 1 (u16 LE)
UnitKind: Storage4096 = 2 (u16 LE)
CatalogVersion: u32 LE
AlgTableFormatVersion: u16 LE
OrganizationIdentity: [u8; 32]
AlgTableDigest: [u8; 32]
LBA: u64 LE
OutputLength: 32 (u32 LE)
Total Encoded Length: 119 bytes
```
- **Rule**: `lba` in `StorageEffectiveMkBindingV1` represents the **canonical logical 4096-byte storage unit address**.
- **Replica Invariant**: The same canonical 4096-byte unit is encrypted once under `StorageEffectiveMkBindingV1(lba)` and dispatched to three distinct physical devices. Each physical device stores the exact same ciphertext block.
- **Physical Slice Offset**: If physical media uses 512-byte hardware sectors, `physical_lba = canonical_lba * (4096 / sector_size) = canonical_lba * 8`.

### 2.2 Physical 3N Media Identification
- A physical replica target is identified by `Replica3nLocation { bus: u16, slot: u16 }` (or unique device UUID / PCI BDF).
- To guarantee media independence:
  - All 3 locations must be mutually distinct: `replica0.loc != replica1.loc`, `replica0.loc != replica2.loc`, and `replica1.loc != replica2.loc`.
  - Any request attempting duplicate dispatch to the same media target is rejected immediately with `PhysicalIoError::DuplicateDevice`.

---

## 3. Authority Origin & Cryptographic Boundary

### 3.1 UEFI Bootloader USB Key Authentication Origin
- Native Kernel does not interact directly with USB hardware controllers during early boot.
- Authority originates in Stage 1 UEFI Bootloader:
  1. Bootloader reads `TUFFkey.json` from the physical USB key.
  2. Bootloader unwraps and verifies the KEC key bundle, verifying `owner_mk`, `tk`, and `pk`.
  3. Bootloader commits validated authentication flags to `TuffHandoffBlockV1` in UEFI runtime variables:
     - `TUFF_HANDOFF_FLAG_TUFFKEY_LOADED` (Bit 0)
     - `TUFF_HANDOFF_FLAG_KEY_BUNDLE_MATCHED` (Bit 1)
     - `TUFF_HANDOFF_FLAG_KEY_TRIPLET_VERIFIED` (Bit 6)
  4. Bootloader sets `BOOT_HANDOFF_REQUIRED_FLAGS` in `BootInfo` passed to `_start`.

### 3.2 Kernel Authority Gate & Fail-Closed Inert State
- `CseStorageAuthorityGate::evaluate_state(handoff_flags)`:
  - If required flags (`TUFFKEY_LOADED | KEY_BUNDLE_MATCHED | KEY_TRIPLET_VERIFIED`) are present: `AuthorityState::Armed`.
  - If any required flag is missing: `AuthorityState::Inert`.
- **Fail-Closed Guarantee**: In `Inert` state, no CSE key derivation is permitted, no encrypted physical writes can be initiated, and the storage layer strictly refuses to claim persistence.

---

## 4. Physical I/O Execution & Quorum Verification

### 4.1 Strict Dispatch Pipeline
No I/O operation may return `completed = true` merely upon driver enqueue or memory buffering. Every replica write must execute the complete five-stage sequence:
1. **Write**: Dispatch payload to device `lba`. Verify written bytes match `expected_bytes`.
2. **Flush Barrier**: Issue hardware cache flush (`VIRTIO_BLK_T_FLUSH` / NVMe Flush) to guarantee non-volatile media persistence.
3. **Readback**: Read back the written byte range from the device into an isolated verification buffer.
4. **Byte Compare**: Perform byte-for-byte comparison against the original payload.
5. **Mark Completed**: Set `completed = true` only after successful compare.

### 4.2 Replicated (3N) Quorum Rule
- For `PlacementCondition::Replicated`:
  - Exactly 3 independent physical devices are invoked.
  - Quorum is strictly **3/3**; partial completions (1/3 or 2/3) fail closed (`completed = false`).
  - No logical success or metadata acknowledgment (FMC/TOD) may be asserted when quorum is incomplete.

---

## 5. Device Driver & Hardware Realization Recommendation

### 5.1 Primary Driver Target: Modern VirtIO-Blk PCI (1.0+) / VirtIO Legacy
- For virtualized baremetal environments and QEMU integration:
  - 3 VirtIO Block devices attached at separate PCI slots (e.g. `(0, 1)`, `(0, 2)`, `(0, 3)`).
  - Devices configured with 512-byte sector emulation, 4096-byte physical block alignment.
  - IO queues allocated from identity-mapped kernel frames.

### 5.2 DMA & Memory Safety
- In 64-bit native paging with W^X enforcement, DMA buffers passed to Block I/O devices must originate from identity-mapped, non-executable data frames managed by the Kernel `FrameAllocator`.
- Stack buffers must not be directly used for hardware bus-master DMA transfers to avoid guard-page faults or cache aliasing.

---

## 6. Forward Compatibility with V3 Roadmap P3-P5

- **Phase P3 (Physical SJN Journal & Pending Chain)**:
  - Uses `PhysicalRwQueue::process_next_replicated` to persist pending chain blocks and FMC records across 3 independent disks.
- **Phase P4 (Content Addressable Storage & Compression)**:
  - Operates above `CseStorageBridge`, feeding 4096-byte plaintext chunks to CSE before queue submission.
- **Phase P5 (TOD / FMC Public Publication)**:
  - Attests verified 3/3 physical persistence before publishing generation milestones to external witnesses.
