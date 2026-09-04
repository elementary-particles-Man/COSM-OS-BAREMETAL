pub fn deadline_from(start_tick: u64, delta_ticks: u64) -> Result<u64, &'static str> {
    if delta_ticks == 0 {
        return Err("sleep duration must be non-zero");
    }
    start_tick
        .checked_add(delta_ticks)
        .ok_or("sleep deadline overflow")
}

pub fn is_due(current_tick: u64, deadline_tick: u64) -> bool {
    current_tick >= deadline_tick
}
