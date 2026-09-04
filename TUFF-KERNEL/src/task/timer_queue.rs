use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::task::Waker;
use spin::Mutex;

static SLEEP_QUEUE: Mutex<BTreeMap<u64, Vec<Waker>>> = Mutex::new(BTreeMap::new());

pub(crate) fn register(deadline_tick: u64, waker: Waker) {
    let mut queue = SLEEP_QUEUE.lock();
    queue.entry(deadline_tick).or_default().push(waker);
}

pub(crate) fn wake_due_tasks(current_tick: u64) {
    let due_wakers = {
        let mut queue = SLEEP_QUEUE.lock();
        let mut due_wakers = Vec::new();
        while let Some(&tick) = queue.keys().next() {
            if tick <= current_tick {
                if let Some(wakers) = queue.remove(&tick) {
                    due_wakers.extend(wakers);
                }
            } else {
                break;
            }
        }
        due_wakers
    };

    for waker in due_wakers {
        waker.wake();
    }
}
