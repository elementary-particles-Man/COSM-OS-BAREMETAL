use super::{Task, TaskId};
use alloc::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::{Context, Poll, Waker};
use crossbeam_queue::ArrayQueue;
use spin::Mutex;

pub struct Executor {
    tasks: BTreeMap<TaskId, Task>,
    task_queue: Arc<ArrayQueue<TaskId>>,
    wake_overflow: Arc<Mutex<VecDeque<TaskId>>>,
    waker_cache: BTreeMap<TaskId, Arc<TaskWaker>>,
    pub wake_drops: Arc<core::sync::atomic::AtomicU64>,
}

impl Executor {
    pub fn new() -> Self {
        Executor {
            tasks: BTreeMap::new(),
            task_queue: Arc::new(ArrayQueue::new(100)),
            wake_overflow: Arc::new(Mutex::new(VecDeque::new())),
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
        self.promote_overflow_wakes();
        let wake_overflow = self.wake_overflow.clone();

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
                        wake_overflow.clone(),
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
        self.promote_overflow_wakes();
    }

    fn promote_overflow_wakes(&self) {
        let mut overflow = self.wake_overflow.lock();
        while let Some(task_id) = overflow.pop_front() {
            if self.task_queue.push(task_id).is_err() {
                overflow.push_front(task_id);
                break;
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
    wake_overflow: Arc<Mutex<VecDeque<TaskId>>>,
    queued: AtomicBool,
}

impl TaskWaker {
    fn new(
        task_id: TaskId,
        task_queue: Arc<ArrayQueue<TaskId>>,
        wake_overflow: Arc<Mutex<VecDeque<TaskId>>>,
    ) -> TaskWaker {
        TaskWaker {
            task_id,
            task_queue,
            wake_overflow,
            queued: AtomicBool::new(false),
        }
    }

    fn wake_task(&self) {
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        if self.task_queue.push(self.task_id).is_err() {
            self.wake_overflow.lock().push_back(self.task_id);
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

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::sync::Arc;
    use core::future::Future;
    use core::pin::Pin;
    use core::sync::atomic::{AtomicU64, Ordering};
    use core::task::{Context, Poll, Waker};

    struct SelfWaking {
        polls: Arc<AtomicU64>,
    }

    impl Future for SelfWaking {
        type Output = ();

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let poll = self.polls.fetch_add(1, Ordering::AcqRel) + 1;
            if poll == 1 {
                cx.waker().wake_by_ref();
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        }
    }

    #[test]
    fn self_wake_is_deferred_to_the_next_epoch() {
        let polls = Arc::new(AtomicU64::new(0));
        let mut executor = Executor::new();
        executor
            .spawn(Task::new(SelfWaking {
                polls: polls.clone(),
            }))
            .unwrap();

        executor.run_ready_tasks();
        assert_eq!(polls.load(Ordering::Acquire), 1);
        assert_eq!(executor.task_queue.len(), 1);

        executor.run_ready_tasks();
        assert_eq!(polls.load(Ordering::Acquire), 2);
        assert!(executor.tasks.is_empty());
    }

    #[test]
    fn full_queue_wake_is_promoted_without_a_drop() {
        let executor = Executor::new();
        for _ in 0..100 {
            executor.task_queue.push(TaskId(1)).unwrap();
        }
        let waker = Arc::new(TaskWaker::new(
            TaskId(2),
            executor.task_queue.clone(),
            executor.wake_overflow.clone(),
        ));
        waker.wake_by_ref();
        waker.wake_by_ref();

        assert_eq!(executor.wake_drops.load(Ordering::Acquire), 0);
        assert_eq!(executor.wake_overflow.lock().len(), 1);
        assert!(waker.queued.load(Ordering::Acquire));

        executor.task_queue.pop();
        executor.promote_overflow_wakes();
        assert_eq!(executor.wake_overflow.lock().len(), 0);
        assert_eq!(executor.task_queue.len(), 100);
        let mut promoted = false;
        for _ in 0..100 {
            if executor.task_queue.pop() == Some(TaskId(2)) {
                promoted = true;
                break;
            }
        }
        assert!(promoted);
    }

    #[test]
    fn queue_capacity_rejects_only_the_overflowing_spawn() {
        let mut executor = Executor::new();
        for _ in 0..100 {
            executor.spawn(Task::new(async {})).unwrap();
        }
        assert!(executor.spawn(Task::new(async {})).is_err());
        assert_eq!(executor.tasks.len(), 100);
    }

    #[test]
    fn wake_after_task_completion_is_ignored() {
        let saved = Arc::new(spin::Mutex::new(None::<Waker>));
        let saved_for_task = saved.clone();
        let mut executor = Executor::new();
        executor
            .spawn(Task::new(async move {
                struct SaveWaker {
                    saved: Arc<spin::Mutex<Option<Waker>>>,
                }

                impl Future for SaveWaker {
                    type Output = ();

                    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
                        *self.saved.lock() = Some(cx.waker().clone());
                        Poll::Ready(())
                    }
                }

                SaveWaker {
                    saved: saved_for_task,
                }
                .await;
            }))
            .unwrap();

        executor.run_ready_tasks();
        saved.lock().take().unwrap().wake();
        executor.run_ready_tasks();
        assert!(executor.tasks.is_empty());
        assert!(executor.waker_cache.is_empty());
    }
}
