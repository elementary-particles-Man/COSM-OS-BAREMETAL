#![cfg(not(target_os = "uefi"))]
include!("../src/storage/block_device.rs");

#[test]
fn range_validation_rejects_zero_misaligned_and_overflow() {
    assert!(validate_range(512, 8192, 0, 0).is_err());
    assert!(validate_range(512, 8192, 1, 513).is_err());
    assert!(validate_range(512, 8192, u64::MAX, 512).is_err());
    assert!(validate_range(512, 8192, 8191, 512).is_ok());
    assert!(validate_range(512, 8192, 8192, 512).is_err());
}
