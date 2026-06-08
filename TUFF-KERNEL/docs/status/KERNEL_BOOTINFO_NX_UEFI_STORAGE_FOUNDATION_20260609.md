# TUFF-OS-BAREMETAL Integration Status Document (2026-06-09)

This status document tracks the integration of the UEFI BootInfo consolidation, module tree alignment, NX paging boundary division, UEFI `exit_boot_services` handoff, and storage metadata primitives into the `TUFF-OS-BAREMETAL` repository.

## Summary of Integration Work

### 1. Consolidating BootInfo (Phase 1) - **Completed**
- Consolidated the duplicate definitions of `BootInfo` in `src/boot_info.rs` and `src/boot/boot_info.rs` into the library-owned struct in `src/boot/boot_info.rs`.
- Removed `src/boot_info.rs` completely.
- Updated `src/main.rs` to import and utilize the unified `BootInfo` from `tuff_kernel::boot::boot_info`.
- Added `boot_services_exited`, `memory_map_captured`, `kernel_image_addr`, and `kernel_image_size` lifecycle and boundary fields to `BootInfo` along with a const constructor `new()`.
- Updated references in `memory::BootMemoryPlan` and elsewhere to align with the unified type.

### 2. Module Tree Alignment (Phase 2) - **Completed**
- Relocated and integrated `cpu_legacy.rs` feature detection and SIMD initialization functions directly into the library's `src/cpu/` module (`src/cpu/features.rs` and `src/cpu/mod.rs`).
- Removed `cpu_legacy.rs` and references to it in `main.rs` and library modules.
- Re-categorized `gpu_legacy.rs` to `src/gpu/legacy_poc.rs` to clearly reflect its status as a Proof-of-Concept/fallback driver.
- Re-categorized `memory_legacy.rs` to `src/memory/early_legacy.rs` to explicitly mark it as an early boot-stage allocator.
- Addressed all import paths across `main.rs`, `paging.rs`, and library crates to ensure compatibility.

### 3. Paging NX Boundary Division (Phase 3) - **Completed**
- Enabled the CPU NXE (No-Execute Enable) bit in EFER MSR.
- Moved paging initialization (`paging::init_paging()`) **after** `exit_boot_services()` to prevent NX page faults from executing UEFI Boot Services code.
- Enforced execution boundaries dynamically:
  - Dynamically located the kernel binary range using the UEFI `LoadedImage` protocol, passing `kernel_image_addr` and `kernel_image_size` to the custom paging table.
  - Dynamically mapped the active kernel image range and runtime services code as executable (`PRESENT | WRITABLE` or `PRESENT`).
  - Mapped all conventional memory (used for heap/stack/etc.) and loader data outside the active code areas as non-executable (`PRESENT | WRITABLE | NO_EXECUTE` / NX).
  - Traversed the UEFI memory descriptors from the captured map to locate MMIO pages and map them as non-executable + uncacheable (`PRESENT | WRITABLE | NO_EXECUTE | CACHE_DISABLE | WRITE_THROUGH`).
- Defined fail-closed Result interfaces for `init_paging` returning a `Result<(), &'static str>` to prevent kernel panics.

### 4. Explicit UEFI Handoff & Exit Boot Services (Phase 4) - **Completed**
- Implemented explicit GOP Graphics Output Protocol lookup and frame buffer capturing prior to boot services termination.
- Captured and copied the physical UEFI memory map right before exit into a clean static mutable array (`BOOT_MEMORY_MAP`), preventing any UEFI borrows/lifetimes from remaining in the consolidated `BootInfo` structure.
- Implemented the UEFI `exit_boot_services` call in `main.rs`.
- Added a robust fallback smoke boot path: if the boot services exit is skipped or fails, the kernel prints a warning, leaves `boot_services_exited` set to `false`, and proceeds with a UEFI-assisted smoke boot.
- Connected the `FrameAllocatorPlan` to initialize from the consolidated `BootInfo` memory map data.

### 5. Storage Primitives (Phase 5) - **Completed**
- Added the metadata primitives and state transition structures in `src/storage/`:
  - `MapChunk`: Represents physical-logical block allocations (4096-byte aligned, supporting `hw_id`, status, sequence, and entries).
  - `DbChunk`: Implements the 2-bit allocation state database chunk (00=free, 01=staged, 10=committed, 11=bad/reserved) and integrates the search logic using `simd::dispatch::find_first_free_2bit_record` to locate the first free slot.
  - `FileIntegrityCommitment` (FIC): Provides structural metadata commitment states.
  - `PhysicalRwQueue`: Implemented the read/write request queue structure (containing payload, issuer ID, placement conditions, and completion signals) returning `Result` without panics.
- Exposed all primitives in `storage/mod.rs`.

---

## Verification and Testing
- **Compilation Check**: Cargo formatting, syntax checks, and release compilation have successfully passed on target `x86_64-unknown-uefi`.
  - Command: `CARGO_TARGET_DIR=/home/flux/target-tuff-baremetal cargo build --release`
- **QEMU Runtime**: QEMU runtime boot execution was not run in this workspace because QEMU simulation scripts/fixtures are not provided in this specific build context (as permitted in instructions).
- **Parent Repository Protection**: No modifications or commits have been made to the parent `TUFF-OS` repository, its `.gitmodules`, or its vendored trees. All modifications were strictly isolated within the `TUFF-OS-BAREMETAL` sub-repository.

---

## Known Deferred Items (Allowed)
- Full `TUFF-FS` file system implementation.
- Real physical disk read/write path.
- Full `MapChunk` evacuation planner.
- Full `DbChunk` allocator integration with a database system.
- Full `FIC` commit protocol.
- Real Vulkan driver.
- Full user/process isolation.
- Full SMP (Symmetric Multiprocessing) support.
