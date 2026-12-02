use std::any::Any;
use std::collections::HashSet;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use futures_util::FutureExt;
use tokio::sync::mpsc;

use crate::error::{SendError, StashError};
use crate::ident::{Pid, ProcessName};
use crate::process::dead_letter::DeadLetterProxy;
use crate::process::driver::{PipeHandle, PipePanic, PipedTask, ProcessWaker, StashHandle};
use crate::process::pid_set::PidSet;
use crate::process::props::{MailboxCapacity, PipeCapacity, StashCapacity};
use crate::process::proxy::ProcessProxy;
use crate::process::registry::ProcessRegistry;
use crate::process::signal::SystemSignal;
use crate::process::spawn::SpawnEnv;
use crate::process::spawnable::SpawnDispatch;
use crate::process::task::{AskTask, ReplySender, TellTask, UserTask};
use crate::process::{Failure, Process, Receive};

use super::wiring;

/// The running process, as seen from its own handlers and lifecycle hooks.
///
/// It gives the process its own pid, name and proxy, and lets it spawn
/// children, watch other processes, stash messages and stop itself.
pub struct ProcessContext<P: Process> {
    pub(crate) pid: Pid,
    pub(crate) name: Option<ProcessName>,
    pub(crate) registry: ProcessRegistry,
    pub(crate) sys_tx: mpsc::Sender<SystemSignal>,
    pub(crate) dead_letter: Option<DeadLetterProxy>,
    pub(crate) self_proxy: ProcessProxy<P>,
    pub(crate) pipe_handle: Option<PipeHandle<P>>,
    pub(crate) stash_handle: Option<StashHandle<P>>,
    pub(crate) waker: ProcessWaker,
    pub(crate) pending_reply: Option<Box<dyn Any + Send + Sync>>,
    /// The failure the running hook, handler or driver declared, taken by the
    /// lifecycle once it returns.
    pub(crate) pending_failure: Option<Failure>,
    pub(crate) parent: Option<Pid>,
    pub(crate) children: PidSet,
    pub(crate) default_idle_timeout: Option<Duration>,
    pub(crate) default_mailbox_capacity: MailboxCapacity,
    pub(crate) default_stash_capacity: StashCapacity,
    pub(crate) default_pipe_capacity: PipeCapacity,
    /// PIDs this process explicitly registered for DeathWatch via `ctx.watch`.
    ///
    /// Used by the lifecycle loop to distinguish hierarchy-only children (where
    /// `on_terminated` must NOT fire) from explicitly-watched children (where it
    /// MUST fire).  Maintained as interior-mutable state so `watch`/`unwatch` can
    /// keep the `&self` signatures the watch/unwatch contract requires.
    pub(crate) explicit_watches: Mutex<HashSet<Pid>>,
}

impl<P: Process> ProcessContext<P> {
    /// Record `pid` as explicitly watched, so its `Terminated` reaches
    /// `on_terminated` even when it is also a hierarchy child.
    pub(crate) fn track_explicit_watch(&self, pid: Pid) {
        self.lock_explicit_watches().insert(pid);
    }

    /// Drop `pid` from the explicit-watch set, returning whether it was there.
    ///
    /// The lifecycle loop uses the return value to decide whether a terminated
    /// child was explicitly watched or hierarchy-only.
    pub(crate) fn untrack_explicit_watch(&self, pid: &Pid) -> bool {
        self.lock_explicit_watches().remove(pid)
    }

    fn lock_explicit_watches(&self) -> MutexGuard<'_, HashSet<Pid>> {
        self.explicit_watches
            .lock()
            .expect("explicit watch set lock was poisoned by a panicking holder")
    }

    /// Returns the pid of this process.
    pub fn pid(&self) -> Pid {
        self.pid
    }

    /// Returns the name this process was spawned with, or `None` if it has no
    /// name.
    pub fn name(&self) -> Option<&ProcessName> {
        self.name.as_ref()
    }

    /// Pid of the process that spawned this one via `ctx.spawn_child`.
    ///
    /// Returns `None` for top-level processes (those spawned via
    /// `ProcessSystem::spawn`).
    pub fn parent(&self) -> Option<&Pid> {
        self.parent.as_ref()
    }

    /// The set of Pids spawned by this process via `ctx.spawn_child`.
    ///
    /// Read-only — the runtime maintains the membership during the process's
    /// lifecycle (entries are auto-removed when a child terminates).
    pub fn children(&self) -> &PidSet {
        &self.children
    }

    /// Immutable reference to this process's own proxy.
    ///
    /// Clone if you need an owned handle (e.g. for Pipe-to-Self where a handler
    /// captures the proxy to schedule a follow-up `tell` to itself).
    pub fn self_proxy(&self) -> &ProcessProxy<P> {
        &self.self_proxy
    }

    /// This process's waker: the one its driver was handed through
    /// [`Driver::attach_waker`](crate::process::Driver::attach_waker).
    ///
    /// A handler calls `ctx.waker().wake()` to have its own driver stop
    /// waiting — a tick driver that honours the waker then ticks at once
    /// instead of waiting out its interval. A driver that does not honour it
    /// is unaffected.
    pub fn waker(&self) -> &ProcessWaker {
        &self.waker
    }

    /// Starts `spawnable` as a child of this process.
    ///
    /// Accepts the same inputs as [`ProcessSystem::spawn`](crate::ProcessSystem::spawn),
    /// with the same outputs.
    ///
    /// The child's `ctx.parent()` returns this process's pid. When this process
    /// stops, it stops its children in reverse spawn order and waits for them
    /// to end.
    ///
    /// # Errors
    ///
    /// For a [`StreamProps`](crate::StreamProps), returns
    /// [`SpawnError`](crate::error::SpawnError) if a stream already exists for
    /// its topic.
    ///
    /// # Shutdown
    ///
    /// Once a [`shutdown`](crate::Shutdown::shutdown) of the system has begun,
    /// the child is not started: the proxy returned names a process that never
    /// ran, whose [`state`](ProcessProxy::state) is
    /// [`Stopped`](crate::ProcessState::Stopped), and this process does not
    /// wait for it when it stops.
    #[allow(private_bounds)]
    pub async fn spawn_child<S: SpawnDispatch>(&mut self, spawnable: S) -> S::Output {
        let env = SpawnEnv::child(
            self.registry.clone(),
            self.dead_letter.clone(),
            self.default_idle_timeout,
            self.default_mailbox_capacity,
            self.default_stash_capacity,
            self.default_pipe_capacity,
            self.pid,
        );
        let registry = env.registry().clone();
        let output = spawnable.spawn_with(&env).await;
        let child_pid = match S::child_pid(&output) {
            Some(pid) => pid,
            None => return output,
        };
        self.register_child_by_pid(child_pid, &registry).await;
        output
    }

    /// Record `proxy` as a child of this process.
    ///
    /// Adds the child Pid to `self.children` and registers this process as an
    /// implicit watcher so the child sends `Terminated` on exit (needed for
    /// `stop_children_and_wait` and `ctx.children` bookkeeping). NOT recorded
    /// in `explicit_watches`, so `on_terminated` is not triggered unless the
    /// user also calls `ctx.watch`.
    ///
    /// Uses `wiring::watch` rather than a direct signal send so that if the
    /// child has already terminated before the Watch is processed, a
    /// `Terminated { why: NotFound }` is delivered to this process's `sys_tx`.
    /// That guarantees `stop_children_and_wait` can drain the child even when
    /// it exits before the Watch registration completes.
    async fn register_child_by_pid(&mut self, child_pid: Pid, registry: &ProcessRegistry) {
        self.children.add(child_pid);
        wiring::watch(
            self.pid,
            child_pid,
            registry,
            &self.sys_tx,
            self.dead_letter.as_ref(),
        )
        .await;
    }

    /// Start watching the process at `target_pid` for termination.
    ///
    /// If the target is alive, a `Watch` signal is sent to its lifecycle loop.
    /// If it is absent from the registry (already stopped), a `WatchRequest` is
    /// routed through `DeadLetterProcess`, which responds with
    /// `Terminated { why: NotFound }`.
    ///
    /// Calling `watch` causes `on_terminated` to be invoked when the target
    /// terminates, regardless of whether the target is also a child process.
    pub async fn watch(&self, target_pid: Pid) {
        self.track_explicit_watch(target_pid);
        wiring::watch(
            self.pid,
            target_pid,
            &self.registry,
            &self.sys_tx,
            self.dead_letter.as_ref(),
        )
        .await;
    }

    /// Requests that this process stop.
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] if the process's signal channel is closed, which
    /// does not happen while one of its handlers is running.
    pub async fn stop_self(&self) -> Result<(), SendError> {
        wiring::stop_self(&self.sys_tx).await
    }

    /// Declares that this process has failed, for its supervisor to act on.
    ///
    /// The declaration takes effect once the running `on_start`, handler,
    /// `on_terminated` or driver `apply` returns: the process's
    /// [`SupervisionStrategy`](crate::SupervisionStrategy) is applied to it,
    /// after the handler's reply, `Ok` or `Err`, has reached the caller of an
    /// `ask`. Declared in `on_stop`, it does not apply the strategy, since the
    /// process is already stopping; a stop that would be reported as
    /// [`Stopped`](crate::TerminatedReason::Stopped) or
    /// [`Timeout`](crate::TerminatedReason::Timeout) is reported as
    /// [`Failed`](crate::TerminatedReason::Failed) at
    /// [`FailedAt::Stop`](crate::FailedAt::Stop) instead.
    ///
    /// Called more than once before the code returns, the last declaration is
    /// the one taken.
    ///
    /// See [`Failure`] for how it differs from returning
    /// [`Receive::Error`](crate::process::Receive::Error).
    pub fn fail(&mut self, failure: Failure) {
        self.pending_failure = Some(failure);
    }

    /// Stop watching the process at `target_pid`.
    ///
    /// No-op if the target is not in the registry.
    pub async fn unwatch(&self, target_pid: Pid) {
        self.untrack_explicit_watch(&target_pid);
        wiring::unwatch(self.pid, target_pid, &self.registry).await;
    }

    /// Save the in-flight message into the stash for later re-delivery.
    ///
    /// Stashed messages are replayed — ahead of newly arrived messages, in
    /// stash order — when [`Self::unstash_all`] or [`Self::unstash`] is called.
    /// An `ask`-originated message keeps its reply channel while stashed, so
    /// the caller stays pending until the message is replayed and handled.
    ///
    /// # Errors
    ///
    /// Returns [`StashError::Full`] when the stash is already at its configured
    /// [`StashCapacity`](crate::StashCapacity). The message is not stashed: a
    /// `tell` is discarded, and an `ask` has its reply channel dropped so the
    /// caller observes [`AskError::ReplyDropped`](crate::error::AskError::ReplyDropped).
    pub async fn stash<M>(&mut self, msg: M) -> Result<(), StashError>
    where
        P: Receive<M>,
        M: 'static + Send + Sync,
    {
        let task: UserTask<P> = match self.take_pending_reply::<M>() {
            Some(reply_tx) => Box::new(AskTask::new(msg, reply_tx)),
            None => Box::new(TellTask::new(msg)),
        };
        match self.stash_handle().try_stash(task) {
            Ok(()) => Ok(()),
            Err(_overflowed) => Err(StashError::Full),
        }
    }

    /// Re-deliver every stashed message ahead of new arrivals, in stash order.
    pub async fn unstash_all(&mut self) {
        self.stash_handle().unstash_all();
    }

    /// Re-deliver the first `n` stashed messages ahead of new arrivals, in
    /// stash order; the remainder stay stashed. Fewer than `n` are replayed
    /// when the stash holds fewer messages.
    pub async fn unstash(&mut self, n: usize) {
        self.stash_handle().unstash(n);
    }

    fn stash_handle(&self) -> &StashHandle<P> {
        self.stash_handle.as_ref().expect(
            "ProcessContext stash API called on a process whose driver tree \
             lacks StashDriver — lifecycle::run is supposed to always compose \
             the Core trio (Message + Pipe + Stash)",
        )
    }

    /// Drops the reply of an in-flight `ask` that a handler panic left behind
    /// here, so its caller observes `ReplyDropped` instead of waiting on a
    /// process that is ending.
    pub(crate) fn finalize(&mut self) {
        self.pending_reply = None;
    }

    pub(crate) fn set_pending_reply(&mut self, reply: Box<dyn Any + Send + Sync>) {
        self.pending_reply = Some(reply);
    }

    pub(crate) fn take_pending_reply<M>(&mut self) -> Option<ReplySender<P, M>>
    where
        P: Receive<M>,
        M: 'static,
    {
        let parked = self.pending_reply.take()?;
        match parked.downcast::<ReplySender<P, M>>() {
            Ok(reply_tx) => Some(*reply_tx),
            Err(parked) => {
                self.pending_reply = Some(parked);
                None
            }
        }
    }

    /// Pipes the result of `fut` back into this process as a message.
    ///
    /// When `fut` resolves, `map` turns its result into a message `M`, which is
    /// delivered through `Receive<M>` like any other tell. This is a
    /// continuation, not reentrancy: the current handler returns before the
    /// follow-up message is handled.
    ///
    /// See [`PipeDriver`](crate::process::PipeDriver) for capacity, panics,
    /// blocking work and cancellation.
    pub fn pipe_to_self<F, M, U>(&self, fut: F, map: U)
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
        M: 'static + Send + Sync,
        U: FnOnce(Result<F::Output, PipePanic>) -> M + Send + 'static,
        P: Receive<M>,
    {
        let handle = match &self.pipe_handle {
            Some(h) => h,
            // Unreachable in normal operation: `lifecycle::run` always
            // composes a `PipeDriver` into the Core driver trio, so every
            // spawned process has a pipe handle.
            None => unreachable!(
                "ProcessContext::pipe_to_self called on a process whose driver tree \
                 lacks PipeDriver — lifecycle::run is supposed to always compose \
                 the Core trio (Message + Pipe + Stash)"
            ),
        };

        let task_fut = async move {
            let result = AssertUnwindSafe(fut)
                .catch_unwind()
                .await
                .map_err(PipePanic::new);
            let msg = map(result);
            let task: UserTask<P> = Box::new(TellTask::new(msg));
            PipedTask::new(task)
        };

        // try_send: on full (bounded buffer exhausted) or on closed
        // (lifecycle terminated), drop silently. Panicking here would crash
        // the still-running shutdown path or surprise the user on a
        // bounded-buffer overload; silent drop matches the plan's
        // pipe-to-self bounded migration.
        let _ = handle.tx.try_send(Box::pin(task_fut));
    }
}
