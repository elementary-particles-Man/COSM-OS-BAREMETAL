pub const PIT_INPUT_HZ: u32 = 1_193_182;
pub const PIT_TARGET_HZ: u32 = 100;
pub const PIT_DIVISOR: u16 = 11_932;
pub const PIT_CHANNEL0_PORT: u16 = 0x40;
pub const PIT_COMMAND_PORT: u16 = 0x43;
pub const PIT_COMMAND_CHANNEL0_LOHI_MODE2_BINARY: u8 = 0x34;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PitConfig {
    pub input_hz: u32,
    pub target_hz: u32,
    pub divisor: u16,
    pub command: u8,
    pub command_port: u16,
    pub channel_port: u16,
    pub divisor_low: u8,
    pub divisor_high: u8,
}

pub const fn canonical_100hz_config() -> PitConfig {
    PitConfig {
        input_hz: PIT_INPUT_HZ,
        target_hz: PIT_TARGET_HZ,
        divisor: PIT_DIVISOR,
        command: PIT_COMMAND_CHANNEL0_LOHI_MODE2_BINARY,
        command_port: PIT_COMMAND_PORT,
        channel_port: PIT_CHANNEL0_PORT,
        divisor_low: (PIT_DIVISOR & 0xff) as u8,
        divisor_high: (PIT_DIVISOR >> 8) as u8,
    }
}
