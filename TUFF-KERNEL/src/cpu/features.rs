/// CPU 機能ビットセット
#[derive(Debug, Default)]
pub struct CpuFeatures {
    pub sse2: bool,
    pub sse4_2: bool,
    pub avx: bool,
    pub avx2: bool,
    pub avx512: bool,
    pub aesni: bool,
    pub rdrand: bool,
}

pub fn detect() -> CpuFeatures {
    let mut features = CpuFeatures::default();

    // CPUID 命令による検出 (Phase 1 はスタブ)
    // AVX/AVX2/AVX-512 の検出ロジックをここに実装予定

    features.sse2 = true; // x86_64 baseline

    features
}

#[derive(Debug, PartialEq, Eq)]
pub enum AccelerationGate {
    DisabledUntilSimdContext,
    SoftwareOnly,
}

pub fn acceleration_gate(_features: &CpuFeatures) -> AccelerationGate {
    // CPUID presence is not sufficient. AVX paths stay disabled until the
    // kernel owns FPU/SIMD context save and restore across all task switches.
    AccelerationGate::DisabledUntilSimdContext
}
