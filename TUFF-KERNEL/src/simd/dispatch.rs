use crate::cpu::features::CpuFeatures;
use core::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelAccelLevel {
    Scalar,
    Sse2,
    Sse4_2,
    Avx,
    Avx2,
}

#[derive(Clone, Copy)]
pub struct SimdDispatch {
    level: KernelAccelLevel,
}

static DISPATCH_LEVEL: AtomicU8 = AtomicU8::new(0);

const fn level_code(level: KernelAccelLevel) -> u8 {
    match level { KernelAccelLevel::Scalar => 0, KernelAccelLevel::Sse2 => 1,
        KernelAccelLevel::Sse4_2 => 2, KernelAccelLevel::Avx => 3, KernelAccelLevel::Avx2 => 4 }
}

const fn decode_level(code: u8) -> KernelAccelLevel {
    match code { 1 => KernelAccelLevel::Sse2, 2 => KernelAccelLevel::Sse4_2,
        3 => KernelAccelLevel::Avx, 4 => KernelAccelLevel::Avx2, _ => KernelAccelLevel::Scalar }
}

impl SimdDispatch {
    pub fn init(features: &CpuFeatures) {
        let xcr0_avx_active = if features.has_osxsave {
            let xcr0 = x86_64::registers::xcontrol::XCr0::read();
            xcr0.contains(
                x86_64::registers::xcontrol::XCr0Flags::SSE
                    | x86_64::registers::xcontrol::XCr0Flags::AVX,
            )
        } else {
            false
        };

        let level = if xcr0_avx_active && features.has_avx2 {
            KernelAccelLevel::Avx2
        } else if xcr0_avx_active {
            KernelAccelLevel::Avx
        } else if features.has_sse4_2 {
            KernelAccelLevel::Sse4_2
        } else if features.has_sse2 {
            KernelAccelLevel::Sse2
        } else {
            KernelAccelLevel::Scalar
        };

        DISPATCH_LEVEL.store(level_code(level), Ordering::Release);
        serial_println!(
            "TUFF-COMMANDER [SIMD-01]: Dispatch level selected: {:?}",
            level
        );
    }

    pub fn get() -> SimdDispatch {
        SimdDispatch { level: decode_level(DISPATCH_LEVEL.load(Ordering::Acquire)) }
    }

    /// Fill memory with zero.
    pub fn memory_zero(&self, dest: *mut u8, count: usize) {
        match self.level {
            // Future: Implement AVX2/SSE2 optimized versions if needed.
            // For now, use core::ptr::write_bytes as a reliable "scalar+" starting point.
            _ => unsafe { core::ptr::write_bytes(dest, 0, count) },
        }
    }

    /// Copy memory from src to dest.
    pub fn memory_copy(&self, dest: *mut u8, src: *const u8, count: usize) {
        match self.level {
            _ => unsafe { core::ptr::copy_nonoverlapping(src, dest, count) },
        }
    }

    /// XOR two byte buffers.
    pub fn xor_bytes(&self, dest: &mut [u8], src: &[u8]) {
        let len = core::cmp::min(dest.len(), src.len());
        match self.level {
            // Simple scalar fallback.
            _ => {
                for i in 0..len {
                    dest[i] ^= src[i];
                }
            }
        }
    }

    /// Find first record with state 00 (free) in a 2-bit bitmap.
    /// Each u64 contains 32 records of 2 bits each.
    pub fn find_first_free_2bit_record(&self, words: &[u64]) -> Option<usize> {
        for (w_idx, &word) in words.iter().enumerate() {
            if word == !0 {
                continue;
            } // All records in this word are non-zero (assuming 00 is free)
              // Actually, if 00 is free, word being !0 means all are 11.
              // If any pair is 00, we find it.

            // Scalar search for the 00 pair.
            for r_idx in 0..32 {
                let state = (word >> (r_idx * 2)) & 0b11;
                if state == 0 {
                    return Some(w_idx * 32 + r_idx);
                }
            }
        }
        None
    }
}

/// Public API for 2-bit bitmap search
pub fn find_first_free_2bit_record(words: &[u64]) -> Option<usize> {
    SimdDispatch::get().find_first_free_2bit_record(words)
}
