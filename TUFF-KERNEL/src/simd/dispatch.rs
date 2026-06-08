use crate::cpu::features::{acceleration_gate, AccelerationGate, CpuFeatures};

/// SIMD 加速用ディスパッチャ。
///
/// This module is policy-only until x86_64 FPU/SIMD context management exists.
#[derive(Debug, PartialEq, Eq)]
pub enum SimdPolicy {
    SoftwareOnly,
    HardwareDispatchBlocked,
}

pub fn policy_for(features: &CpuFeatures) -> SimdPolicy {
    match acceleration_gate(features) {
        AccelerationGate::DisabledUntilSimdContext => SimdPolicy::HardwareDispatchBlocked,
        AccelerationGate::SoftwareOnly => SimdPolicy::SoftwareOnly,
    }
}

#[allow(dead_code)]
pub fn dispatch_optimized_hash(data: &[u8]) -> u64 {
    software_hash(data)
}

fn software_hash(data: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
