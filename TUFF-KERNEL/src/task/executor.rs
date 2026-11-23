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

    pub fn is_idle(&self) -> bool {
        self.task_queue.is_empty() && self.wake_overflow.lock().is_empty()
    }

    fn sleep_if_idle(&self) {
        x86_64::instructions::interrupts::disable();
        self.promote_overflow_wakes();
        if self.is_idle() {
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

    #[test]
    fn primary_queue_empty_with_no_overflow_is_idle() {
        let executor = Executor::new();
        assert!(executor.is_idle());
        assert_eq!(executor.wake_overflow.lock().len(), 0);
        assert_eq!(executor.task_queue.len(), 0);
    }

    #[test]
    fn primary_queue_full_with_pending_overflow_is_not_idle() {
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
        assert_eq!(executor.wake_overflow.lock().len(), 1);
        assert!(!executor.is_idle());
    }

    #[test]
    fn repeated_wake_during_overflow_promotion_preserves_ordering() {
        let executor = Executor::new();
        for _ in 0..100 {
            executor.task_queue.push(TaskId(1)).unwrap();
        }
        let waker_a = Arc::new(TaskWaker::new(
            TaskId(10),
            executor.task_queue.clone(),
            executor.wake_overflow.clone(),
        ));
        let waker_b = Arc::new(TaskWaker::new(
            TaskId(20),
            executor.task_queue.clone(),
            executor.wake_overflow.clone(),
        ));
        waker_a.wake_by_ref();
        waker_b.wake_by_ref();
        assert_eq!(executor.wake_overflow.lock().len(), 2);

        // Pop 1 entry, promote 1
        executor.task_queue.pop();
        executor.promote_overflow_wakes();
        assert_eq!(executor.wake_overflow.lock().len(), 1);
        assert_eq!(executor.wake_overflow.lock().front(), Some(&TaskId(20)));

        // Another wake arrives
        let waker_c = Arc::new(TaskWaker::new(
            TaskId(30),
            executor.task_queue.clone(),
            executor.wake_overflow.clone(),
        ));
        waker_c.wake_by_ref();
        assert_eq!(executor.wake_overflow.lock().len(), 2);

        // Pop all and promote
        while executor.task_queue.pop().is_some() {}
        executor.promote_overflow_wakes();
        assert_eq!(executor.wake_overflow.lock().len(), 0);
        assert_eq!(executor.task_queue.len(), 2);
        assert_eq!(executor.task_queue.pop(), Some(TaskId(20)));
        assert_eq!(executor.task_queue.pop(), Some(TaskId(30)));
    }

    #[test]
    fn wake_arriving_near_idle_transition_is_promoted_and_not_stranded() {
        let executor = Executor::new();
        // Simulate wake arriving directly in overflow before idle transition
        executor.wake_overflow.lock().push_back(TaskId(77));
        assert!(!executor.is_idle());

        // In idle transition, promote_overflow_wakes is invoked
        executor.promote_overflow_wakes();
        assert_eq!(executor.task_queue.pop(), Some(TaskId(77)));
        assert!(executor.is_idle());
    }

    #[test]
    fn duplicate_wake_coalescing_retains_single_entry() {
        let executor = Executor::new();
        let waker = Arc::new(TaskWaker::new(
            TaskId(42),
            executor.task_queue.clone(),
            executor.wake_overflow.clone(),
        ));
        for _ in 0..10 {
            waker.wake_by_ref();
        }
        assert_eq!(executor.task_queue.len(), 1);
        assert_eq!(executor.wake_overflow.lock().len(), 0);
    }

    #[test]
    fn self_waking_spinner_competing_with_timer_tasks_bounded_epochs() {
        let mut executor = Executor::new();
        let spinner_polls = Arc::new(AtomicU64::new(0));
        let timer_done = Arc::new(core::sync::atomic::AtomicBool::new(false));

        struct Spinner {
            polls: Arc<AtomicU64>,
            done: Arc<core::sync::atomic::AtomicBool>,
        }
        impl Future for Spinner {
            type Output = ();
            fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
                let _p = self.polls.fetch_add(1, Ordering::SeqCst) + 1;
                if self.done.load(Ordering::SeqCst) {
                    Poll::Ready(())
                } else {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
            }
        }

        struct TimerTask {
            executed: Arc<core::sync::atomic::AtomicBool>,
        }
        impl Future for TimerTask {
            type Output = ();
            fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
                self.executed.store(true, Ordering::SeqCst);
                Poll::Ready(())
            }
        }

        let timer_ran = Arc::new(core::sync::atomic::AtomicBool::new(false));
        executor
            .spawn(Task::new(Spinner {
                polls: spinner_polls.clone(),
                done: timer_done.clone(),
            }))
            .unwrap();
        executor
            .spawn(Task::new(TimerTask {
                executed: timer_ran.clone(),
            }))
            .unwrap();

        // Epoch 1: both tasks are polled once
        executor.run_ready_tasks();
        assert_eq!(spinner_polls.load(Ordering::SeqCst), 1);
        assert!(timer_ran.load(Ordering::SeqCst));
        assert_eq!(executor.task_queue.len(), 1); // spinner re-queued

        // Spinner completes when timer_done is set
        timer_done.store(true, Ordering::SeqCst);
        executor.run_ready_tasks();
        assert_eq!(spinner_polls.load(Ordering::SeqCst), 2);
        assert!(executor.is_idle());
    }

    #[test]
    fn repeated_dispatch_epochs_under_queue_pressure() {
        let mut executor = Executor::new();
        let completed = Arc::new(AtomicU64::new(0));

        // Fill 100 in primary queue
        for _ in 0..100 {
            let c = completed.clone();
            executor
                .spawn(Task::new(async move {
                    c.fetch_add(1, Ordering::SeqCst);
                }))
                .unwrap();
        }

        // Add 50 into overflow
        for i in 10001..=10050 {
            let task_id = TaskId(i);
            let c = completed.clone();
            executor.tasks.insert(
                task_id,
                Task {
                    id: task_id,
                    future: alloc::boxed::Box::pin(async move {
                        c.fetch_add(1, Ordering::SeqCst);
                    }),
                },
            );
            let waker = Arc::new(TaskWaker::new(
                task_id,
                executor.task_queue.clone(),
                executor.wake_overflow.clone(),
            ));
            waker.wake_by_ref();
        }

        assert_eq!(executor.task_queue.len(), 100);
        assert_eq!(executor.wake_overflow.lock().len(), 50);

        // Epoch 1
        executor.run_ready_tasks();
        assert_eq!(completed.load(Ordering::SeqCst), 100);
        assert_eq!(executor.task_queue.len(), 50);
        assert_eq!(executor.wake_overflow.lock().len(), 0);
        assert!(!executor.is_idle());

        // Epoch 2
        executor.run_ready_tasks();
        assert_eq!(completed.load(Ordering::SeqCst), 150);
        assert_eq!(executor.task_queue.len(), 0);
        assert_eq!(executor.wake_overflow.lock().len(), 0);
        assert!(executor.is_idle());
    }
}
