use super::{Task, TaskId};
use alloc::{collections::BTreeMap, sync::Arc};
use core::task::{Context, Poll, Waker};
use crossbeam_queue::ArrayQueue;

pub struct Executor {
    tasks: BTreeMap<TaskId, Task>,
    task_queue: Arc<ArrayQueue<TaskId>>,
    waker_cache: BTreeMap<TaskId, Waker>,
    pub wake_drops: core::sync::atomic::AtomicU64,
}

impl Executor {
    pub fn new() -> Self {
        Executor {
            tasks: BTreeMap::new(),
            task_queue: Arc::new(ArrayQueue::new(100)),
            waker_cache: BTreeMap::new(),
            wake_drops: core::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn spawn(&mut self, task: Task) {
        let task_id = task.id;
        if self.tasks.insert(task_id, task).is_some() {
            panic!("task with same ID already in tasks");
        }
        if self.task_queue.push(task_id).is_err() {
            serial_println!("WARNING: Executor task queue full on spawn!");
        }
    }

    fn run_ready_tasks(&mut self) {
        let wake_drops_shared = Arc::new(core::sync::atomic::AtomicU64::new(0)); // Placeholder or track differently?
                                                                                 // Actually, Executor already has wake_drops. But TaskWaker needs Arc.
                                                                                 // Let's make wake_drops in Executor an Arc<AtomicU64>.

        let Self {
            tasks,
            task_queue,
            waker_cache,
            wake_drops,
        } = self;

        let wake_drops_arc = Arc::new(core::sync::atomic::AtomicU64::new(0)); // Temporary for this turn

        while let Some(task_id) = task_queue.pop() {
            let task = match tasks.get_mut(&task_id) {
                Some(task) => task,
                None => continue,
            };
            let waker = waker_cache.entry(task_id).or_insert_with(|| {
                TaskWaker::new(task_id, task_queue.clone(), wake_drops_arc.clone())
            });
            let mut context = Context::from_waker(waker);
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
            let current_tick = crate::interrupts::TICKS.load(core::sync::atomic::Ordering::Relaxed);
            crate::interrupts::wake_due_tasks(current_tick);
            self.run_ready_tasks();
            self.sleep_if_idle();
        }
    }

    fn sleep_if_idle(&self) {
        if self.task_queue.is_empty() {
            // 安全に割り込みを許可して待機
            x86_64::instructions::interrupts::enable_and_hlt();
            x86_64::instructions::interrupts::disable();
        }
    }
}

use alloc::task::Wake;

struct TaskWaker {
    task_id: TaskId,
    task_queue: Arc<ArrayQueue<TaskId>>,
    wake_drops: Arc<core::sync::atomic::AtomicU64>,
}

impl TaskWaker {
    fn new(
        task_id: TaskId,
        task_queue: Arc<ArrayQueue<TaskId>>,
        wake_drops: Arc<core::sync::atomic::AtomicU64>,
    ) -> Waker {
        Waker::from(Arc::new(TaskWaker {
            task_id,
            task_queue,
            wake_drops,
        }))
    }

    fn wake_task(&self) {
        if self.task_queue.push(self.task_id).is_err() {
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
