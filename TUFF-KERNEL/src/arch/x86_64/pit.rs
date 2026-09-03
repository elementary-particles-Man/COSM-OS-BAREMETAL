use super::pit_policy::{canonical_100hz_config, PitConfig};
use super::port::outb;

pub fn program_canonical_100hz() -> PitConfig {
    let config = canonical_100hz_config();
    outb(config.command_port, config.command);
    outb(config.channel_port, config.divisor_low);
    outb(config.channel_port, config.divisor_high);
    config
}
