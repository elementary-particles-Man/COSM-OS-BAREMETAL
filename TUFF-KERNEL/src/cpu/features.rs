use core::arch::x86_64::{__cpuid, __cpuid_count};
use x86_64::registers::control::{Cr4, Cr4Flags};
use x86_64::registers::xcontrol::{XCr0, XCr0Flags};

#[derive(Debug, Default, Clone, Copy)]
pub struct CpuFeatures {
    pub has_mmx: bool,
    pub has_sse: bool,
    pub has_sse2: bool,
    pub has_sse3: bool,
    pub has_ssse3: bool,
    pub has_sse4_1: bool,
    pub has_sse4_2: bool,
    pub has_sse4a: bool,
    pub has_avx: bool,
    pub has_avx2: bool,
    pub has_fma3: bool,
    pub has_aes: bool,
    pub has_sha: bool,
    pub has_bmi1: bool,
    pub has_bmi2: bool,
    pub has_amdv: bool,
    pub has_osxsave: bool,
    pub has_xsave: bool,
    pub has_rdrand: bool,
    pub has_avx512f: bool,
}

impl CpuFeatures {
    pub fn can_enable_avx(&self) -> bool {
        (self.has_osxsave || self.has_xsave) && self.has_avx
    }

    pub fn can_enable_avx512(&self) -> bool {
        // Disabled in this pass because XSAVE area sizing is not implemented.
        false
    }
}

pub fn detect() -> CpuFeatures {
    let mut features = CpuFeatures::default();

    let max_basic_leaf = unsafe { __cpuid(0).eax };

    // Leaf 1: Basic features (EDX for MMX/SSE, ECX for SSE3-SSE4.2/AVX/AES)
    if max_basic_leaf >= 1 {
        let res1 = unsafe { __cpuid(1) };
        features.has_mmx = (res1.edx & (1 << 23)) != 0;
        features.has_sse = (res1.edx & (1 << 25)) != 0;
        features.has_sse2 = (res1.edx & (1 << 26)) != 0;
        features.has_sse3 = (res1.ecx & (1 << 0)) != 0;
        features.has_ssse3 = (res1.ecx & (1 << 9)) != 0;
        features.has_fma3 = (res1.ecx & (1 << 12)) != 0;
        features.has_sse4_1 = (res1.ecx & (1 << 19)) != 0;
        features.has_sse4_2 = (res1.ecx & (1 << 20)) != 0;
        features.has_aes = (res1.ecx & (1 << 25)) != 0;
        features.has_xsave = (res1.ecx & (1 << 26)) != 0;
        features.has_osxsave = (res1.ecx & (1 << 27)) != 0;
        features.has_avx = (res1.ecx & (1 << 28)) != 0;
        features.has_rdrand = (res1.ecx & (1 << 30)) != 0;
    }

    // Leaf 7, Subleaf 0: Extended features (EBX for BMI1/BMI2/AVX2, ECX for SHA)
    if max_basic_leaf >= 7 {
        let res7 = unsafe { __cpuid_count(7, 0) };
        features.has_bmi1 = (res7.ebx & (1 << 3)) != 0;
        features.has_avx2 = (res7.ebx & (1 << 5)) != 0;
        features.has_bmi2 = (res7.ebx & (1 << 8)) != 0;
        features.has_avx512f = (res7.ebx & (1 << 16)) != 0;
        features.has_sha = (res7.ebx & (1 << 29)) != 0;
    }

    // Extended Leaf 0x80000001: AMD-specific features (SSE4a) and AMD-V
    let max_extended_leaf = unsafe { __cpuid(0x8000_0000).eax };
    if max_extended_leaf >= 0x8000_0001 {
        let res81 = unsafe { __cpuid(0x8000_0001) };
        features.has_sse4a = (res81.ecx & (1 << 6)) != 0;
        features.has_amdv = (res81.ecx & (1 << 2)) != 0;
    }

    features
}

pub fn log_features(f: &CpuFeatures) {
    serial_println!("COSM-COMMANDER [CPU-01]: Feature Detection Result:");
    serial_println!(
        "  ISA: MMX:{:1} SSE:{:1} SSE2:{:1} SSE3:{:1} SSSE3:{:1} SSE4.1:{:1} SSE4.2:{:1} SSE4a:{:1}",
        f.has_mmx as u8, f.has_sse as u8, f.has_sse2 as u8, f.has_sse3 as u8, f.has_ssse3 as u8, f.has_sse4_1 as u8, f.has_sse4_2 as u8, f.has_sse4a as u8
    );
    serial_println!(
        "  EXT: AVX:{:1} AVX2:{:1} FMA3:{:1} BMI1:{:1} BMI2:{:1} AES:{:1} SHA:{:1} AMD-V:{:1}",
        f.has_avx as u8,
        f.has_avx2 as u8,
        f.has_fma3 as u8,
        f.has_bmi1 as u8,
        f.has_bmi2 as u8,
        f.has_aes as u8,
        f.has_sha as u8,
        f.has_amdv as u8
    );
    serial_println!(
        "  OS:  OSXSAVE:{:1} XSAVE:{:1} RDRAND:{:1} AVX512F:{:1}",
        f.has_osxsave as u8,
        f.has_xsave as u8,
        f.has_rdrand as u8,
        f.has_avx512f as u8
    );
}

pub fn enable_simd(features: &CpuFeatures) {
    if !features.can_enable_avx() {
        serial_println!(
            "COSM-COMMANDER [CPU-02]: SIMD enable skipped. AVX/OSXSAVE gate is not satisfied."
        );
        return;
    }

    serial_println!("COSM-COMMANDER [CPU-02]: Enabling SIMD register state...");
    unsafe {
        // Enable OSXSAVE in CR4 before touching XCR0.
        let mut cr4 = Cr4::read();
        cr4.insert(Cr4Flags::OSXSAVE);
        Cr4::write(cr4);

        // Enable X87, SSE, and AVX state. AVX-512 state is gated separately.
        let mut xcr0 = XCr0::read();
        xcr0.insert(XCr0Flags::X87 | XCr0Flags::SSE | XCr0Flags::AVX);

        if features.can_enable_avx512() {
            xcr0.insert(XCr0Flags::OPMASK | XCr0Flags::ZMM_HI256 | XCr0Flags::HI16_ZMM);
        }

        XCr0::write(xcr0);
    }

    if features.can_enable_avx512() {
        serial_println!("=> Hardware SIMD Vector Registers Unlocked: AVX + AVX-512 state.");
    } else {
        serial_println!("=> Hardware SIMD Vector Registers Unlocked: AVX state.");
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum AccelerationGate {
    DisabledUntilSimdContext,
    SoftwareOnly,
}

pub fn acceleration_gate(_features: &CpuFeatures) -> AccelerationGate {
    AccelerationGate::DisabledUntilSimdContext
}
