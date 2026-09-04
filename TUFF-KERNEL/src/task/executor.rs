use super::{Task, TaskId};
use alloc::{collections::BTreeMap, sync::Arc};
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::{Context, Poll, Waker};
use crossbeam_queue::ArrayQueue;

pub struct Executor {
    tasks: BTreeMap<TaskId, Task>,
    task_queue: Arc<ArrayQueue<TaskId>>,
    waker_cache: BTreeMap<TaskId, Arc<TaskWaker>>,
    pub wake_drops: Arc<core::sync::atomic::AtomicU64>,
}

impl Executor {
    pub fn new() -> Self {
        Executor {
            tasks: BTreeMap::new(),
            task_queue: Arc::new(ArrayQueue::new(100)),
            waker_cache: BTreeMap::new(),
            wake_drops: Arc::new(core::sync::atomic::AtomicU64::new(0)),
        }
    }

    pub fn spawn(&mut self, task: Task) -> Result<(), &'static str> {
        let task_id = task.id;
        if self.tasks.contains_key(&task_id) {
            return Err("task with same ID already in tasks");
        }
        self.tasks.insert(task_id, task);
        if self.task_queue.push(task_id).is_err() {
            self.tasks.remove(&task_id);
            return Err("executor task queue full");
        }
        Ok(())
    }

    fn run_ready_tasks(&mut self) {
        let wake_drops = self.wake_drops.clone();

        let Self {
            tasks,
            task_queue,
            waker_cache,
            ..
        } = self;

        let epoch_budget = task_queue.len();
        for _ in 0..epoch_budget {
            let task_id = match task_queue.pop() {
                Some(task_id) => task_id,
                None => break,
            };
            let task = match tasks.get_mut(&task_id) {
                Some(task) => task,
                None => continue,
            };
            let task_waker = waker_cache
                .entry(task_id)
                .or_insert_with(|| {
                    Arc::new(TaskWaker::new(
                        task_id,
                        task_queue.clone(),
                        wake_drops.clone(),
                    ))
                })
                .clone();
            task_waker.queued.store(false, Ordering::Release);
            let waker = Waker::from(task_waker);
            let mut context = Context::from_waker(&waker);
            match task.poll(&mut context) {
                Poll::Ready(()) => {
                    tasks.remove(&task_id);
                    waker_cache.remove(&task_id);
                }
                Poll::Pending => {}
            }
        }
    }

    pub fn run(&mut self) -> ! {
        loop {
            let current_tick = crate::interrupts::timer_ticks();
            crate::task::timer_queue::wake_due_tasks(current_tick);
            self.run_ready_tasks();
            self.sleep_if_idle();
        }
    }

    fn sleep_if_idle(&self) {
        x86_64::instructions::interrupts::disable();
        if self.task_queue.is_empty() {
            x86_64::instructions::interrupts::enable_and_hlt();
        } else {
            x86_64::instructions::interrupts::enable();
        }
    }
}

use alloc::task::Wake;

struct TaskWaker {
    task_id: TaskId,
    task_queue: Arc<ArrayQueue<TaskId>>,
    wake_drops: Arc<core::sync::atomic::AtomicU64>,
    queued: AtomicBool,
}

impl TaskWaker {
    fn new(
        task_id: TaskId,
        task_queue: Arc<ArrayQueue<TaskId>>,
        wake_drops: Arc<core::sync::atomic::AtomicU64>,
    ) -> TaskWaker {
        TaskWaker {
            task_id,
            task_queue,
            wake_drops,
            queued: AtomicBool::new(false),
        }
    }

    fn wake_task(&self) {
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        if self.task_queue.push(self.task_id).is_err() {
            self.queued.store(false, Ordering::Release);
            // Increment drop counter instead of panicking
            self.wake_drops
                .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_task();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.wake_task();
    }
}
