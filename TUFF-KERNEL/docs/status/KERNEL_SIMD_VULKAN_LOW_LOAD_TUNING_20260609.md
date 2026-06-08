# TUFF-KERNEL SIMD Dispatch & Low-Load Kernel Wake Path Tuning Status

Date: 2026-06-09
Status: Completed / Standalone Validation Passed

## 1. CPU Feature Detection Coverage
The kernel implements runtime detection via the CPUID instruction for the following features:
- **ISA Extensions:** MMX, SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2, SSE4a
- **Extended Features:** AVX, AVX2, FMA3, AES, SHA, BMI1, BMI2
- **Virtualization:** AMD-V (SVM)
- **OS Control & Protection:** OSXSAVE, XSAVE, RDRAND, AVX512F

## 2. SIMD Dispatch Policy and Scalar Fallback
- **Dispatch Level Gating:** AVX, AVX2, and FMA3 acceleration paths are strictly gated by checking CPUID feature flags, OSXSAVE enablement, and actual XCR0 registers (`SSE` and `AVX` flags must be active).
- **AVX-512 Status:** Disabled in this pass because dynamic XSAVE area sizing is not implemented.
- **Acceleration Routines:**
  - `memory_zero`, `memory_copy`, `xor_bytes`, and `find_first_free_2bit_record` are implemented in `SimdDispatch`.
  - All accelerated routines retain a reliable scalar fallback to guarantee correctness under any CPU topology.
- **Bitmap Search Primitive:** A 2-bit bitmap free-record search primitive has been added/maintained for future `DBChunk` usage.

## 3. SleepFuture & Timer Wake Fix (P0 Regression Fix)
- **Problem:** Previously, the `SleepFuture` would dead-stop or loop busy using CPU cycles. Doing wake handling inside the interrupt handler could trigger unsafe memory allocations or spinlock deadlocks.
- **Fix (Low-load wake path):**
  - Moved all waker waking/removing logic (`wake_due_tasks`) from the timer interrupt context to the `Executor` run loop (thread context).
  - The timer interrupt handler is simplified to a minimal hot path: incrementing `TICKS` atomic counter and notifying PIC EOI. It does not allocate memory and does not issue serial logs.
  - The `Executor::run` loop checks for and wakes due tasks at the start of each iteration using `wake_due_tasks`, preventing busy-wait loops and allowing the CPU to safely `hlt` when idle.
  - **Waker Deduplication:** Added a `registered: bool` field to `SleepFuture` to ensure that a single `SleepFuture` instance registers at most one waker, avoiding duplicate waker registration overhead and potential busy-wake loops.
  - **Wake Drops Accounting:** Refactored `Executor::wake_drops` to be a shared `Arc<AtomicU64>` counter initialized once in `Executor::new`. This counter is cloned and passed to `TaskWaker` instances, ensuring that task queue push failures are correctly tracked in the shared counter rather than discarded on temporary allocations.

## 4. Vulkan/GPU Gating and Fallback Policy
- **Gating Mechanism:** GPU/Vulkan support is gated by the `GpgpuKernelPolicy` check. If policy verification is absent, the system gracefully falls back to CPU-only execution path.
- **Protection:** The kernel avoids issuance of arbitrary MMIO writes to unverified PCI BARs.
- **Vulkan Submission:** No real Vulkan command submission is claimed until a fully verified hardware driver is initialized.

## 5. Deferred Items
The following items are deferred to future integration passes:
- Full `DBChunk` and `MapChunk` implementations.
- Real hardware-backed Vulkan submission driver.
- Full `BootInfo` consolidation.
- Full NX mapping split in paging initialization.
