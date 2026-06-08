use core::arch::x86_64::{__cpuid, __cpuid_count};
use x86_64::registers::control::{Cr4, Cr4Flags};
use x86_64::registers::xcontrol::{XCr0, XCr0Flags};

#[derive(Debug, Default)]
pub struct CpuFeatures {
    pub has_osxsave: bool,
    pub has_avx: bool,
    pub has_avx2: bool,
    pub has_avx512f: bool,
    pub has_vaes: bool,
    pub has_rdrand: bool,
}

impl CpuFeatures {
    pub fn can_enable_avx(&self) -> bool {
        self.has_osxsave && self.has_avx
    }

    pub fn can_enable_avx512(&self) -> bool {
        self.can_enable_avx() && self.has_avx512f
    }
}

pub fn detect_features() -> CpuFeatures {
    let mut features = CpuFeatures::default();

    // Leaf 1: Basic features
    let res1 = unsafe { __cpuid(1) };
    features.has_osxsave = (res1.ecx & (1 << 27)) != 0;
    features.has_avx = (res1.ecx & (1 << 28)) != 0;
    features.has_rdrand = (res1.ecx & (1 << 30)) != 0;

    // Leaf 7, Subleaf 0: Extended features
    let res7 = unsafe { __cpuid_count(7, 0) };
    features.has_avx2 = (res7.ebx & (1 << 5)) != 0;
    features.has_avx512f = (res7.ebx & (1 << 16)) != 0;
    features.has_vaes = (res7.ecx & (1 << 9)) != 0;

    features
}

pub fn log_features(f: &CpuFeatures) {
    serial_println!("TUFF-COMMANDER [CPU-01]: Feature Detection Result:");
    serial_println!(
        "  OSXSAVE:  {}",
        if f.has_osxsave {
            "SUPPORTED"
        } else {
            "MISSING"
        }
    );
    serial_println!(
        "  AVX:      {}",
        if f.has_avx { "SUPPORTED" } else { "MISSING" }
    );
    serial_println!(
        "  AVX2:     {}",
        if f.has_avx2 { "SUPPORTED" } else { "MISSING" }
    );
    serial_println!(
        "  AVX-512F: {}",
        if f.has_avx512f {
            "SUPPORTED"
        } else {
            "MISSING"
        }
    );
    serial_println!(
        "  VAES:     {}",
        if f.has_vaes { "SUPPORTED" } else { "MISSING" }
    );
    serial_println!(
        "  RDRAND:   {}",
        if f.has_rdrand { "SUPPORTED" } else { "MISSING" }
    );
}

pub fn enable_simd(features: &CpuFeatures) {
    if !features.can_enable_avx() {
        serial_println!(
            "TUFF-COMMANDER [CPU-02]: SIMD enable skipped. AVX/OSXSAVE gate is not satisfied."
        );
        return;
    }

    serial_println!("TUFF-COMMANDER [CPU-02]: Enabling SIMD register state...");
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
