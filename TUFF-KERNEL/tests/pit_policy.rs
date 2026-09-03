#[path = "../src/arch/x86_64/pit_policy.rs"]
mod pit_policy;

use pit_policy::{
    canonical_100hz_config, PIT_CHANNEL0_PORT, PIT_COMMAND_CHANNEL0_LOHI_MODE2_BINARY,
    PIT_COMMAND_PORT, PIT_DIVISOR, PIT_INPUT_HZ, PIT_TARGET_HZ,
};

#[test]
fn canonical_pit_input_frequency_is_1193182_hz() {
    assert_eq!(PIT_INPUT_HZ, 1_193_182);
}

#[test]
fn canonical_pit_target_frequency_is_100_hz() {
    assert_eq!(PIT_TARGET_HZ, 100);
}

#[test]
fn canonical_pit_divisor_is_11932() {
    assert_eq!(PIT_DIVISOR, 11_932);
}

#[test]
fn canonical_pit_divisor_bytes_are_9c_2e() {
    let config = canonical_100hz_config();
    assert_eq!(config.divisor_low, 0x9c);
    assert_eq!(config.divisor_high, 0x2e);
}

#[test]
fn canonical_pit_command_is_channel0_lohi_mode2_binary() {
    assert_eq!(PIT_COMMAND_CHANNEL0_LOHI_MODE2_BINARY, 0x34);
    assert_eq!(canonical_100hz_config().command, 0x34);
}

#[test]
fn canonical_pit_ports_are_40_and_43() {
    let config = canonical_100hz_config();
    assert_eq!(PIT_CHANNEL0_PORT, 0x40);
    assert_eq!(PIT_COMMAND_PORT, 0x43);
    assert_eq!(config.channel_port, 0x40);
    assert_eq!(config.command_port, 0x43);
}

#[test]
fn canonical_pit_frequency_error_is_below_20_ppm() {
    let config = canonical_100hz_config();
    let expected = u64::from(config.target_hz) * u64::from(config.divisor);
    let input = u64::from(config.input_hz);
    let difference = input.abs_diff(expected);
    let error_ppm = difference * 1_000_000 / input;
    assert!(error_ppm < 20, "PIT frequency error is {error_ppm} ppm");
}
