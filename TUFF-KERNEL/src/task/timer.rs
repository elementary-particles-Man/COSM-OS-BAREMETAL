use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};

use crate::interrupts;

pub struct Sleep {
    deadline_tick: u64,
    registered: bool,
}

pub fn sleep_ticks(delta_ticks: u64) -> Result<Sleep, &'static str> {
    if !interrupts::timer_source_initialized() {
        return Err("canonical timer source is not initialized");
    }
    let start_tick = interrupts::timer_ticks();
    let deadline_tick = super::timer_policy::deadline_from(start_tick, delta_ticks)?;
    Ok(Sleep {
        deadline_tick,
        registered: false,
    })
}

pub fn sleep_until(deadline_tick: u64) -> Result<Sleep, &'static str> {
    if !interrupts::timer_source_initialized() {
        return Err("canonical timer source is not initialized");
    }
    Ok(Sleep {
        deadline_tick,
        registered: false,
    })
}

impl Sleep {
    pub fn deadline_tick(&self) -> u64 {
        self.deadline_tick
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let current_tick = interrupts::timer_ticks();
        if super::timer_policy::is_due(current_tick, self.deadline_tick) {
            return Poll::Ready(());
        }

        if !self.registered {
            super::timer_queue::register(self.deadline_tick, cx.waker().clone());
            self.registered = true;
        }
        Poll::Pending
    }
}
