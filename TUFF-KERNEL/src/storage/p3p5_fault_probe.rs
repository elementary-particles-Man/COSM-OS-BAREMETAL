//! Test-only crash boundaries inside the real publication path.
//!
//! The feature is deliberately opt-in.  A selected boundary emits its marker
//! only after the enclosing write/flush/readback hook has returned, then holds
//! the guest before the next persistence operation.

#[inline(never)]
pub fn stop(point: &str) {
    let selected = match point {
        "FMC_REPLICA3_VERIFIED_PRE_EVIDENCE" => cfg!(feature = "p3p5-stop-fmc3"),
        "EVIDENCE_REPLICA1_VERIFIED_PRE_REPLICA2" => cfg!(feature = "p3p5-stop-evidence1"),
        "EVIDENCE_REPLICA2_VERIFIED_PRE_REPLICA3" => cfg!(feature = "p3p5-stop-evidence2"),
        "EVIDENCE_REPLICA3_VERIFIED_PRE_CURRENT_SWAP" => cfg!(feature = "p3p5-stop-evidence3"),
        "P3_P5_H02_HUMAN_COMMIT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP" => {
            cfg!(feature = "p3p5-stop-h02")
        }
        "P3_P5_H03_HUMAN_REJECT_EVIDENCE2_VERIFIED_PRE_REPLICA3" => {
            cfg!(feature = "p3p5-stop-h03")
        }
        "P3_P5_H04_HUMAN_REJECT_EVIDENCE3_VERIFIED_PRE_CURRENT_SWAP" => {
            cfg!(feature = "p3p5-stop-h04")
        }
        _ => false,
    };
    if !selected {
        return;
    }
    serial_println!("TUFF-STORAGE: P3P5_FAULT_BOUNDARY={} VERIFIED", point);
    loop {
        core::hint::spin_loop();
    }
}
