use std::collections::VecDeque;
use std::future::Future;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;

use crate::error::HandlerError;
use crate::process::driver::Driver;
use crate::process::finalize::Finalize;
use crate::process::task::UserTask;
use crate::process::{Process, ProcessContext};

struct StashInner<P: Process> {
    capacity: NonZeroUsize,
    stashed: VecDeque<UserTask<P>>,
    ready: VecDeque<UserTask<P>>,
}

/// The stash and ready queues shared by the `StashDriver` and every
/// `StashHandle`.
pub(crate) struct StashQueue<P: Process> {
    inner: Arc<Mutex<StashInner<P>>>,
}

impl<P: Process> StashQueue<P> {
    fn new(capacity: NonZeroUsize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(StashInner {
                capacity,
                stashed: VecDeque::new(),
                ready: VecDeque::new(),
            })),
        }
    }

    fn try_stash(&self, task: UserTask<P>) -> Result<(), UserTask<P>> {
        let mut inner = self
            .inner
            .lock()
            .expect("stash lock was poisoned by a panicking holder");
        if inner.stashed.len() >= inner.capacity.get() {
            return Err(task);
        }
        inner.stashed.push_back(task);
        Ok(())
    }

    fn unstash(&self, n: usize) {
        let mut inner = self
            .inner
            .lock()
            .expect("stash lock was poisoned by a panicking holder");
        let count = n.min(inner.stashed.len());
        for _ in 0..count {
            let task = inner
                .stashed
                .pop_front()
                .expect("count is bounded by stashed.len()");
            inner.ready.push_back(task);
        }
    }

    fn unstash_all(&self) {
        let mut inner = self
            .inner
            .lock()
            .expect("stash lock was poisoned by a panicking holder");
        let drained = std::mem::take(&mut inner.stashed);
        inner.ready.extend(drained);
    }

    fn pop_ready(&self) -> Option<UserTask<P>> {
        self.inner
            .lock()
            .expect("stash lock was poisoned by a panicking holder")
            .ready
            .pop_front()
    }
}

impl<P: Process> Clone for StashQueue<P> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

/// Empties both queues, so the caller of every `ask` still in them observes
/// `ReplyDropped`.
#[async_trait]
impl<P: Process> Finalize for StashQueue<P> {
    async fn finalize(&mut self) {
        // Finalize runs outside the lifecycle's panic guard, so a lock poisoned
        // by an earlier panic must not end the task here. Clearing under the
        // lock is sound: dropping a task drops its reply sender and never takes
        // this lock again.
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.stashed.clear();
        inner.ready.clear();
    }
}

pub(crate) struct StashDriver<P: Process> {
    queue: StashQueue<P>,
}

impl<P: Process> StashDriver<P> {
    pub(crate) fn new(capacity: NonZeroUsize) -> Self {
        Self {
            queue: StashQueue::new(capacity),
        }
    }

    pub(crate) fn handle(&self) -> StashHandle<P> {
        StashHandle {
            queue: self.queue.clone(),
        }
    }

    pub(crate) fn queue(&self) -> StashQueue<P> {
        self.queue.clone()
    }
}

impl<P: Process> Driver<P> for StashDriver<P> {
    type Event = UserTask<P>;

    fn next(&mut self) -> impl Future<Output = Option<Self::Event>> + Send {
        let popped = self.queue.pop_ready();
        async move {
            match popped {
                Some(task) => Some(task),
                None => std::future::pending().await,
            }
        }
    }

    async fn apply(
        &mut self,
        state: &mut P,
        ctx: &mut ProcessContext<P>,
        ev: Self::Event,
    ) -> Result<(), HandlerError> {
        ev.run(state, ctx).await
    }
}

pub(crate) struct StashHandle<P: Process> {
    queue: StashQueue<P>,
}

impl<P: Process> Clone for StashHandle<P> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
        }
    }
}

impl<P: Process> StashHandle<P> {
    pub(crate) fn try_stash(&self, task: UserTask<P>) -> Result<(), UserTask<P>> {
        self.queue.try_stash(task)
    }

    pub(crate) fn unstash(&self, n: usize) {
        self.queue.unstash(n);
    }

    pub(crate) fn unstash_all(&self) {
        self.queue.unstash_all();
    }
}
