# TUFF-KERNEL P0 Boot and Memory Safety Boundary Status (2026-06-09)

## Overview
This document tracks the hardening and build restoration of the TUFF-KERNEL P0 boundary. The focus is on separating the UEFI boot phase from the kernel phase, correcting memory protection logs, and reducing executor instability.

## Status Summary
- **Target Architecture**: x86_64 (Baremetal)
- **Status**: Build restored with P0 hardening stubs.
- **Last Updated**: 2026-06-09

## Key Fixes & Improvements

### 1. Build Restoration (VirtioBlk Stub)
- **Issue**: `main.rs` referenced `VirtioBlk` but the implementation was either missing or mismatched.
- **Fix**: Restored `src/virtio_blk.rs` as a safe stub matching the expected shape. Real disk I/O is deferred.
- **Constraint**: `VirtioBlk::perform_installation` only logs status and does not perform real writes.

### 2. BootInfo Boundary Skeleton
- **Issue**: Mixing of UEFI-owned data and kernel-owned state was implicit.
- **Fix**: Introduced `src/boot_info.rs` with a kernel-owned `BootInfo` structure.
- **Deferred**: Full `exit_boot_services` transition and memory map conversion are TODO.

### 3. GPU BAR Misuse Prevention
- **Issue**: PCI bus scan was directly writing to BAR0 as a raw framebuffer.
- **Fix**: Gated `test_draw` call in `pci.rs`. PCI scan now only logs GPU detection and returns the base address.
- **Reasoning**: Raw BAR0 access without proper MMIO mapping/attributes is unsafe.

### 4. Paging NX Status Correction
- **Issue**: Paging logs claimed "NX-Protection active" while `NORMAL_MEMORY` lacked `NO_EXECUTE`.
- **Fix**: Updated `paging.rs` logs to accurately reflect "NXE bit enabled". Introduced `KERNEL_TEXT` and `KERNEL_DATA` flags for future isolation.

### 5. Executor Stability
- **Issue**: `SleepFuture` caused a wake storm by self-requeuing on every poll. `ArrayQueue` full caused kernel panic.
- **Fix**:
    - Removed unconditional `wake_by_ref` in `SleepFuture::poll`.
    - Replaced `expect("queue full")` with non-panicking warning/ignore in `Executor`.

## Known Deferred Items (TODO)
- **Memory Map Transition**: Converting UEFI memory map to kernel-owned frame allocator.
- **Full NX Isolation**: Mapping kernel sections with correct RX/RW+NX permissions.
- **Real VirtIO I/O**: Implementing actual block device communication.
- **UEFI Exit**: Formally exiting boot services and taking full ownership of the system.

## Validation Results
- `cargo check`: Passed (after resolving module conflicts).
- `cargo build`: Verified with `x86_64-unknown-none` target.
