use std::collections::{HashSet, VecDeque};
use std::num::NonZeroUsize;
use std::panic::AssertUnwindSafe;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::future::Either;
use futures_util::FutureExt;
use tokio::sync::mpsc;
use tracing::Instrument;

use crate::ident::{Pid, ProcessName};
use crate::process::dead_letter::DeadLetterProxy;
use crate::process::driver::{
    Combine, Driver, FusedDriver, MessageDriver, PipeDriver, PipePanic, ProcessWaker, StashDriver,
    StashHandle,
};
use crate::process::finalize::Finalizer;
use crate::process::pid_set::PidSet;
use crate::process::props::{MailboxCapacity, PipeCapacity, StashCapacity};
use crate::process::registry::{Origin, ProcessRegistry};
use crate::process::signal::SystemSignal;
use crate::process::supervision::{
    supervise, Recovery, RestartTracker, StopFailure, SupervisionConfig,
};
use crate::process::task::UserTask;
use crate::process::watch::{SharedProcessState, Terminated, TerminatedReason};
use crate::process::{FailedAt, Process, ProcessContext, ProcessProxy, ProcessState};

/// Resolved parameters every spawn needs to wire into the lifecycle loop.
///
/// One named struct instead of a long `lifecycle_loop` argument list, so
/// adding a resource axis touches one place.
pub(crate) struct LifecycleConfig<P: Process, D: Driver<P>> {
    pub(crate) process: P,
    pub(crate) process_name: Option<ProcessName>,
    pub(crate) registry: ProcessRegistry,
    pub(crate) mailbox_capacity: NonZeroUsize,
    pub(crate) pipe_capacity: NonZeroUsize,
    pub(crate) stash_capacity: NonZeroUsize,
    pub(crate) driver: D,
    pub(crate) timeout: Option<Duration>,
    pub(crate) dead_letter: Option<DeadLetterProxy>,
    pub(crate) supervision: SupervisionConfig<P>,
    pub(crate) origin: Origin,
    pub(crate) default_idle_timeout: Option<Duration>,
    pub(crate) default_mailbox_capacity: MailboxCapacity,
    pub(crate) default_stash_capacity: StashCapacity,
    pub(crate) default_pipe_capacity: PipeCapacity,
}

pub(crate) async fn run<P: Process, D: Driver<P>>(cfg: LifecycleConfig<P, D>) -> ProcessProxy<P> {
    let LifecycleConfig {
        process,
        process_name,
        registry,
        mailbox_capacity,
        pipe_capacity,
        stash_capacity,
        driver: user_driver,
        timeout,
        dead_letter,
        supervision,
        origin,
        default_idle_timeout,
        default_mailbox_capacity,
        default_stash_capacity,
        default_pipe_capacity,
    } = cfg;

    let (user_tx, user_rx) = mpsc::channel::<UserTask<P>>(mailbox_capacity.get());
    let (sys_tx, sys_rx) = mpsc::channel::<SystemSignal>(32);

    let pid = Pid::next();

    let proxy = ProcessProxy {
        pid,
        user_tx,
        sys_tx: sys_tx.clone(),
        dead_letter: dead_letter.clone(),
        registry: registry.clone(),
        state: SharedProcessState::new(),
    };

    let any_proxy = proxy.clone().into();
    let registered = registry
        .register(pid, any_proxy, process_name.as_ref(), origin)
        .await;
    if registered.is_err() {
        // The registry closed for a shutdown: the process never starts. Its
        // receivers are dropped on return, so the proxy's channels are closed
        // and every send through it is refused.
        proxy.state.store(ProcessState::Stopped);
        return proxy;
    }

    let stash_driver = StashDriver::<P>::new(stash_capacity);
    let stash_handle = stash_driver.handle();
    let mut finalizer = Finalizer::default();
    finalizer.register(Box::new(stash_driver.queue()));
    let core = Combine::new(
        stash_driver,
        Combine::new(
            MessageDriver::new(user_rx),
            PipeDriver::<P>::with_capacity(pipe_capacity),
        ),
    );
    let driver_tree = Combine::new(core, FusedDriver::new(user_driver));

    let fut = lifecycle_loop(LifecycleLoopArgs {
        process,
        process_name: process_name.clone(),
        registry: registry.clone(),
        pid,
        driver: driver_tree,
        stash_handle,
        finalizer,
        sys_tx,
        sys_rx,
        timeout,
        dead_letter,
        supervision,
        self_proxy: proxy.clone(),
        parent: origin.parent(),
        default_idle_timeout,
        default_mailbox_capacity,
        default_stash_capacity,
        default_pipe_capacity,
    })
    .instrument(process_span(pid, process_name.as_ref()));

    #[cfg(tokio_unstable)]
    let task_name = match &process_name {
        Some(name) => format!("process-{}", name),
        None => format!("process-{}", pid),
    };

    #[cfg(not(tokio_unstable))]
    tokio::spawn(fut);

    #[cfg(tokio_unstable)]
    {
        let _ = tokio::task::Builder::new()
            .name(&task_name)
            .spawn(fut)
            .expect("unexpected error occurred from tokio-runtime.");
    }

    proxy
}

/// The span a process's whole task runs in. `name` is declared empty and
/// recorded only for a named process, so an unnamed one carries no `name`.
fn process_span(pid: Pid, name: Option<&ProcessName>) -> tracing::Span {
    let span = tracing::info_span!("process", pid = %pid, name = tracing::field::Empty);
    if let Some(name) = name {
        span.record("name", tracing::field::display(name));
    }
    span
}

/// Per-loop arguments. Same collapsing rationale as `LifecycleConfig` but
/// scoped to the loop itself so the long-lived loop function does not need
/// to peel each field off positionally.
struct LifecycleLoopArgs<P: Process, D: Driver<P>> {
    process: P,
    process_name: Option<ProcessName>,
    registry: ProcessRegistry,
    pid: Pid,
    driver: D,
    stash_handle: StashHandle<P>,
    finalizer: Finalizer,
    sys_tx: mpsc::Sender<SystemSignal>,
    sys_rx: mpsc::Receiver<SystemSignal>,
    timeout: Option<Duration>,
    dead_letter: Option<DeadLetterProxy>,
    supervision: SupervisionConfig<P>,
    self_proxy: ProcessProxy<P>,
    parent: Option<Pid>,
    default_idle_timeout: Option<Duration>,
    default_mailbox_capacity: MailboxCapacity,
    default_stash_capacity: StashCapacity,
    default_pipe_capacity: PipeCapacity,
}

async fn lifecycle_loop<P: Process, D: Driver<P>>(args: LifecycleLoopArgs<P, D>) {
    let LifecycleLoopArgs {
        process,
        process_name,
        registry,
        pid,
        driver,
        stash_handle,
        mut finalizer,
        sys_tx,
        mut sys_rx,
        timeout,
        dead_letter,
        supervision,
        self_proxy,
        parent,
        default_idle_timeout,
        default_mailbox_capacity,
        default_stash_capacity,
        default_pipe_capacity,
    } = args;

    let mut driver = driver;
    let mut watchers: HashSet<Pid> = HashSet::new();
    let mut restart_tracker = RestartTracker::new();
    let lifecycle_state = self_proxy.state.clone();

    let pipe_handle = driver.pipe_handle();
    let waker = ProcessWaker::new();
    driver.attach_waker(waker.clone());

    let mut ctx = ProcessContext {
        pid,
        name: process_name.clone(),
        registry: registry.clone(),
        sys_tx: sys_tx.clone(),
        dead_letter: dead_letter.clone(),
        self_proxy,
        pipe_handle,
        stash_handle: Some(stash_handle),
        waker,
        pending_reply: None,
        pending_failure: None,
        parent,
        children: PidSet::new(),
        default_idle_timeout,
        default_mailbox_capacity,
        default_stash_capacity,
        default_pipe_capacity,
        explicit_watches: Mutex::new(HashSet::new()),
    };

    // Everything that runs user code (hooks, handlers, the user driver) is
    // polled under this one `catch_unwind`, and a panic there is the death of
    // the process. The teardown after it is runtime code only and runs either
    // way, on the same `ctx` and `watchers` the guarded future only borrows.
    // The guarded future owns `state` and `driver`, so the unwind drops them
    // and the mailbox is closed before the state reads `Stopping`.
    let guarded = async {
        let mut state = process;
        let mut driver = driver;

        // A driver that opts out (e.g., tick / poll sources) has no meaningful
        // "idle" notion, so the idle-timeout timer must stay disarmed even when
        // the caller configured `IdleTimeout::After(_)`.
        let timeout = if driver.supports_idle_timeout() {
            timeout
        } else {
            None
        };

        let timeout_fn = move || match timeout {
            Some(dur) => Either::Left(tokio::time::sleep(dur)),
            None => Either::Right(std::future::pending::<()>()),
        };

        tokio::pin! {
            let timeout = timeout_fn();
        }

        state.on_start(&mut ctx).await;
        let started = recover(
            &mut state,
            &mut ctx,
            &mut sys_rx,
            &mut watchers,
            &supervision,
            &mut restart_tracker,
            FailedAt::Start,
        )
        .await;

        let ending = match started {
            Some(ending) => ending,
            None => {
                lifecycle_state.store(ProcessState::Running);
                loop {
                    tokio::select! {
                        biased;
                        Some(sys_sig) = sys_rx.recv() => {
                            match sys_sig {
                                SystemSignal::Stop => break Ending::of(TerminatedReason::Stopped),
                                SystemSignal::Poison => break Ending::of(TerminatedReason::Poisoned),
                                SystemSignal::Watch { watcher_pid } => {
                                    watchers.insert(watcher_pid);
                                }
                                SystemSignal::Unwatch { watcher_pid } => {
                                    watchers.remove(&watcher_pid);
                                }
                                SystemSignal::Terminated { who, why } => {
                                    if ctx.children.contains(&who) {
                                        ctx.children.remove(&who);
                                        let was_explicit =
                                            ctx.untrack_explicit_watch(&who);
                                        if was_explicit {
                                            state.on_terminated(Terminated { who, why }, &mut ctx).await;
                                        }
                                    } else {
                                        ctx.untrack_explicit_watch(&who);
                                        state.on_terminated(Terminated { who, why }, &mut ctx).await;
                                    }
                                    if let Some(ending) = recover(
                                        &mut state,
                                        &mut ctx,
                                        &mut sys_rx,
                                        &mut watchers,
                                        &supervision,
                                        &mut restart_tracker,
                                        FailedAt::Running,
                                    )
                                    .await
                                    {
                                        break ending;
                                    }
                                }
                            }
                        }
                        event = driver.next() => {
                            match event {
                                Some(ev) => {
                                    driver.apply(&mut state, &mut ctx, ev).await;
                                    timeout.set(timeout_fn());
                                    if let Some(ending) = recover(
                                        &mut state,
                                        &mut ctx,
                                        &mut sys_rx,
                                        &mut watchers,
                                        &supervision,
                                        &mut restart_tracker,
                                        FailedAt::Running,
                                    )
                                    .await
                                    {
                                        break ending;
                                    }
                                },
                                None => break Ending::of(TerminatedReason::Stopped),
                            }
                        }
                        _ = &mut timeout => {
                            break Ending::of(TerminatedReason::Timeout);
                        }
                    }
                }
            }
        };

        // A child may be blocked inside its own handler on an `ask` that waits in
        // this mailbox, and that child cannot take the `Stop` sent below until
        // the ask returns. Dropping the driver tree closes the mailbox and drops
        // every queued task, so such an ask returns `ReplyDropped` and the wait
        // for the children can end. The mailbox is closed before the state reads
        // `Stopping`, so a sender that sees `Stopping` is always refused.
        drop(driver);
        lifecycle_state.store(ProcessState::Stopping);

        let mut reason = ending.reason;
        if reason != TerminatedReason::Poisoned && !ending.on_stop_ran {
            state.on_stop(&mut ctx).await;
            if let Some(failure) = ctx.pending_failure.take() {
                reason = StopFailure::new(failure).report(reason);
            }
        }

        reason
    };
    let outcome = AssertUnwindSafe(guarded).catch_unwind().await;
    let reason = match outcome {
        Ok(reason) => reason,
        Err(payload) => {
            tracing::error!(panic = %PipePanic::new(payload), "process panicked");
            // As with `poison()`, `on_stop` is not called, and the strategy's
            // restart does not apply.
            lifecycle_state.store(ProcessState::Stopping);
            TerminatedReason::Poisoned
        }
    };

    // Dropping the driver did not release what `ctx` and the stash still hold
    // for a caller. A child blocked on one of those replies cannot take the
    // `Stop` sent below, so they are released first, however the process ended.
    finalizer.finalize().await;
    ctx.finalize();

    stop_children_and_wait(&mut ctx, &mut sys_rx, &mut watchers).await;

    registry.unregister(pid, process_name.as_ref()).await;
    lifecycle_state.store(ProcessState::Stopped);

    // Drain any Watch signals that arrived after the last select! iteration
    // but before unregister, so we notify those watchers too.
    while let Ok(sig) = sys_rx.try_recv() {
        if let SystemSignal::Watch { watcher_pid } = sig {
            watchers.insert(watcher_pid);
        }
    }

    for watcher_pid in &watchers {
        if let Some(proxy) = registry.lookup(*watcher_pid).await {
            let _ = proxy
                .send_system_signal(SystemSignal::Terminated {
                    who: pid,
                    why: reason,
                })
                .await;
        }
    }

    // Always notify the parent (if any) so that `stop_children_and_wait`
    // can complete even when the parent has previously called `unwatch` on
    // this child.
    //
    // - Parent is in `watchers` (either from spawn_child's implicit Watch or from
    //   an explicit ctx.watch call): the watcher loop above already sent
    //   `Terminated`; skip the extra notification to avoid a duplicate.
    // - Parent is NOT in `watchers` (parent called ctx.unwatch): send `Terminated`
    //   via this fallback so the parent's stop_children_and_wait can still drain.
    if let Some(parent_pid) = parent {
        if !watchers.contains(&parent_pid) {
            if let Some(proxy) = registry.lookup(parent_pid).await {
                let _ = proxy
                    .send_system_signal(SystemSignal::Terminated {
                        who: pid,
                        why: reason,
                    })
                    .await;
            }
        }
    }
}

async fn send_stop_to_children<P: Process>(ctx: &mut ProcessContext<P>) {
    let child_pids: Vec<Pid> = ctx.children.iter_rev().copied().collect();

    for cpid in &child_pids {
        match ctx.registry.lookup(*cpid).await {
            Some(proxy) => {
                let _ = proxy.send_system_signal(SystemSignal::Stop).await;
            }
            None => {
                ctx.children.remove(cpid);
            }
        }
    }
}

/// Drain `ctx.children`: send `Stop` to each child (reverse order),
/// then block on `sys_rx` until every child has reported `Terminated`.
///
/// `Watch` / `Unwatch` signals arriving during the wait are recorded in
/// `watchers` so the eventual termination notification reaches them. The
/// user's `on_terminated` is **not** invoked here — `on_stop` has already run
/// and re-entering user code while the lifecycle is being torn down would
/// invalidate the user's reasoning about reentrancy.
async fn stop_children_and_wait<P: Process>(
    ctx: &mut ProcessContext<P>,
    sys_rx: &mut mpsc::Receiver<SystemSignal>,
    watchers: &mut HashSet<Pid>,
) {
    send_stop_to_children(ctx).await;

    while !ctx.children.is_empty() {
        match sys_rx.recv().await {
            Some(SystemSignal::Terminated { who, .. }) if ctx.children.contains(&who) => {
                ctx.children.remove(&who);
                ctx.untrack_explicit_watch(&who);
            }
            Some(SystemSignal::Watch { watcher_pid }) => {
                watchers.insert(watcher_pid);
            }
            Some(SystemSignal::Unwatch { watcher_pid }) => {
                watchers.remove(&watcher_pid);
            }
            Some(_) => {}
            None => break,
        }
    }
}

/// Signals deferred during a supervision-restart child drain that must be
/// handled after the children have stopped.
struct RestartDeferred {
    /// `Some` if a `Stop` or `Poison` signal arrived while waiting — the
    /// restart should be aborted and the process should exit with this reason.
    abort: Option<TerminatedReason>,
    /// Non-child `Terminated` notifications received during the wait; replayed
    /// to the new process state after a successful restart.
    pending_terminated: Vec<(Pid, TerminatedReason)>,
}

/// Variant of `stop_children_and_wait` used during supervision restart.
///
/// Unlike the normal-termination path, this function preserves signals that
/// would otherwise be lost while waiting for children to stop:
///
/// - `Stop` / `Poison` → stored in [`RestartDeferred::abort`] so the caller
///   can abort the restart and propagate the reason.
/// - `Terminated` for an explicit-watch child → collected in
///   [`RestartDeferred::pending_terminated`] for replay to the new state.
/// - `Terminated` for a hierarchy-only child (not in explicit_watches) → bookkeeping
///   only; removed from `ctx.children` but not replayed.
/// - `Terminated` for an external death-watch (not a child) → collected for replay.
///
/// This function does not call `on_stop`; the caller calls it first.  The
/// caller tracks whether `on_stop` was already called so the post-loop
/// cleanup does not call it a second time.
async fn stop_children_for_restart<P: Process>(
    ctx: &mut ProcessContext<P>,
    sys_rx: &mut mpsc::Receiver<SystemSignal>,
    watchers: &mut HashSet<Pid>,
) -> RestartDeferred {
    send_stop_to_children(ctx).await;

    let mut abort: Option<TerminatedReason> = None;
    let mut pending_terminated: Vec<(Pid, TerminatedReason)> = Vec::new();

    while !ctx.children.is_empty() {
        match sys_rx.recv().await {
            Some(SystemSignal::Terminated { who, why }) => {
                defer_terminated(ctx, who, why, &mut pending_terminated);
            }
            Some(SystemSignal::Stop) => {
                if abort.is_none() {
                    abort = Some(TerminatedReason::Stopped);
                }
            }
            Some(SystemSignal::Poison) => {
                abort = Some(TerminatedReason::Poisoned);
            }
            Some(SystemSignal::Watch { watcher_pid }) => {
                watchers.insert(watcher_pid);
            }
            Some(SystemSignal::Unwatch { watcher_pid }) => {
                watchers.remove(&watcher_pid);
            }
            None => break,
        }
    }

    RestartDeferred {
        abort,
        pending_terminated,
    }
}

/// Records a `Terminated` that arrives while a restart is underway, to be
/// replayed to the rebuilt state: an external death-watch's always, a child's
/// only if it was explicitly watched. A child leaves `ctx.children` either way.
fn defer_terminated<P: Process>(
    ctx: &mut ProcessContext<P>,
    who: Pid,
    why: TerminatedReason,
    pending_terminated: &mut Vec<(Pid, TerminatedReason)>,
) {
    let is_child = ctx.children.contains(&who);
    if is_child {
        ctx.children.remove(&who);
    }
    let was_explicit = ctx.untrack_explicit_watch(&who);
    if was_explicit || !is_child {
        pending_terminated.push((who, why));
    }
}

/// How the guarded part of the lifecycle ended.
struct Ending {
    reason: TerminatedReason,
    /// Set when a restart that was cut short already ran `on_stop` for the
    /// current state, so the teardown does not run it again.
    on_stop_ran: bool,
}

impl Ending {
    /// An end that has not run `on_stop` yet.
    fn of(reason: TerminatedReason) -> Self {
        Self {
            reason,
            on_stop_ran: false,
        }
    }
}

/// Applies the strategy to the failure the code that just returned declared,
/// if it declared one. Returns the end of the process, or `None` when it goes
/// on, restarted or not.
async fn recover<P: Process>(
    state: &mut P,
    ctx: &mut ProcessContext<P>,
    sys_rx: &mut mpsc::Receiver<SystemSignal>,
    watchers: &mut HashSet<Pid>,
    supervision: &SupervisionConfig<P>,
    restarts: &mut RestartTracker,
    at: FailedAt,
) -> Option<Ending> {
    let failure = ctx.pending_failure.take()?;
    match supervise(failure, at, &supervision.strategy, restarts) {
        Recovery::Continue => None,
        Recovery::End(reason) => Some(Ending::of(reason)),
        Recovery::Restart { retry_after } => {
            restart(
                state,
                ctx,
                sys_rx,
                watchers,
                supervision,
                restarts,
                retry_after,
            )
            .await
        }
    }
}

/// Rebuilds the state: `on_stop`, stop the children, wait `retry_after`, then
/// the producer and `on_start`, and replay what the old state was not told.
///
/// A failure the new `on_start` or a replayed `on_terminated` declares is
/// supervised like any other, so it may restart again, counted again, or end
/// the process. A `Stop` or `Poison` during the drain or the wait ends the
/// process without a rebuild. Returns the end of the process, or `None` once
/// the rebuilt state runs.
async fn restart<P: Process>(
    state: &mut P,
    ctx: &mut ProcessContext<P>,
    sys_rx: &mut mpsc::Receiver<SystemSignal>,
    watchers: &mut HashSet<Pid>,
    supervision: &SupervisionConfig<P>,
    restarts: &mut RestartTracker,
    retry_after: Option<Duration>,
) -> Option<Ending> {
    let mut retry_after = retry_after;
    let mut replay: VecDeque<(Pid, TerminatedReason)> = VecDeque::new();

    'rebuild: loop {
        state.on_stop(ctx).await;
        let stop_failure = ctx.pending_failure.take().map(StopFailure::new);

        let deferred = stop_children_for_restart(ctx, sys_rx, watchers).await;
        let mut pending_terminated = deferred.pending_terminated;
        let abort = match (deferred.abort, retry_after) {
            (Some(reason), _) => Some(reason),
            (None, Some(wait)) => {
                wait_retry_after(ctx, sys_rx, watchers, &mut pending_terminated, wait).await
            }
            (None, None) => None,
        };
        replay.extend(pending_terminated);
        if let Some(reason) = abort {
            let reason = match stop_failure {
                Some(stop_failure) => stop_failure.report(reason),
                None => reason,
            };
            return Some(Ending {
                reason,
                on_stop_ran: true,
            });
        }

        *state = (supervision.producer)();
        state.on_start(ctx).await;
        let mut at = FailedAt::Start;
        loop {
            if let Some(failure) = ctx.pending_failure.take() {
                match supervise(failure, at, &supervision.strategy, restarts) {
                    Recovery::Continue => {}
                    Recovery::End(reason) => return Some(Ending::of(reason)),
                    Recovery::Restart { retry_after: next } => {
                        retry_after = next;
                        continue 'rebuild;
                    }
                }
            }
            let (who, why) = replay.pop_front()?;
            state.on_terminated(Terminated { who, why }, ctx).await;
            at = FailedAt::Running;
        }
    }
}

/// Waits `retry_after` before a rebuild, still taking system signals: a `Stop`
/// or `Poison` cuts the wait short and is returned, `Watch` / `Unwatch` update
/// `watchers`, and a `Terminated` is kept for the rebuilt state.
async fn wait_retry_after<P: Process>(
    ctx: &mut ProcessContext<P>,
    sys_rx: &mut mpsc::Receiver<SystemSignal>,
    watchers: &mut HashSet<Pid>,
    pending_terminated: &mut Vec<(Pid, TerminatedReason)>,
    retry_after: Duration,
) -> Option<TerminatedReason> {
    let wait = tokio::time::sleep(retry_after);
    tokio::pin!(wait);
    loop {
        tokio::select! {
            biased;
            Some(sys_sig) = sys_rx.recv() => match sys_sig {
                SystemSignal::Stop => return Some(TerminatedReason::Stopped),
                SystemSignal::Poison => return Some(TerminatedReason::Poisoned),
                SystemSignal::Watch { watcher_pid } => {
                    watchers.insert(watcher_pid);
                }
                SystemSignal::Unwatch { watcher_pid } => {
                    watchers.remove(&watcher_pid);
                }
                SystemSignal::Terminated { who, why } => {
                    defer_terminated(ctx, who, why, pending_terminated);
                }
            },
            _ = &mut wait => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;

    use crate::process::finalize::Finalize;
    use crate::process::props::SupervisionStrategy;
    use crate::process::supervision::SupervisionConfig;
    use crate::process::task::UserTask;

    struct NoOpProcess;
    impl Process for NoOpProcess {}

    struct PendingNeverIdleDriver;

    impl Driver<NoOpProcess> for PendingNeverIdleDriver {
        type Event = ();

        fn next(&mut self) -> impl Future<Output = Option<Self::Event>> + Send {
            std::future::pending()
        }

        async fn apply(
            &mut self,
            _state: &mut NoOpProcess,
            _ctx: &mut ProcessContext<NoOpProcess>,
            _ev: (),
        ) {
        }

        fn supports_idle_timeout(&self) -> bool {
            false
        }
    }

    /// Arguments for a loop over `driver` under a fresh pid, with the sender
    /// of its system channel.
    fn loop_args<D: Driver<NoOpProcess>>(
        registry: ProcessRegistry,
        driver: D,
        timeout: Option<Duration>,
        finalizer: Finalizer,
    ) -> (
        LifecycleLoopArgs<NoOpProcess, D>,
        mpsc::Sender<SystemSignal>,
    ) {
        let pid = Pid::next();
        let (sys_tx, sys_rx) = mpsc::channel::<SystemSignal>(32);

        let supervision = SupervisionConfig {
            producer: Box::new(|| NoOpProcess),
            strategy: SupervisionStrategy::Stop,
        };

        let (self_user_tx, _self_user_rx) = mpsc::channel::<UserTask<NoOpProcess>>(32);
        let self_proxy = ProcessProxy::<NoOpProcess> {
            pid,
            user_tx: self_user_tx,
            sys_tx: sys_tx.clone(),
            dead_letter: None,
            registry: registry.clone(),
            state: SharedProcessState::new(),
        };

        let stash_driver = StashDriver::<NoOpProcess>::new(
            NonZeroUsize::new(8).expect("literal stash capacity must be > 0"),
        );
        let stash_handle = stash_driver.handle();

        let args = LifecycleLoopArgs {
            process: NoOpProcess,
            process_name: None,
            registry,
            pid,
            driver,
            stash_handle,
            finalizer,
            sys_tx: sys_tx.clone(),
            sys_rx,
            timeout,
            dead_letter: None,
            supervision,
            self_proxy,
            parent: None,
            default_idle_timeout: None,
            default_mailbox_capacity: MailboxCapacity::Inherit,
            default_stash_capacity: StashCapacity::Inherit,
            default_pipe_capacity: PipeCapacity::Inherit,
        };
        (args, sys_tx)
    }

    #[tokio::test]
    async fn lifecycle_loop_disarms_idle_timer_when_driver_opts_out() {
        let registry = ProcessRegistry::new();

        let watcher_pid = Pid::next();
        let (watcher_user_tx, _watcher_user_rx) = mpsc::channel::<UserTask<NoOpProcess>>(32);
        let (watcher_sys_tx, mut watcher_sys_rx) = mpsc::channel::<SystemSignal>(32);
        let watcher_proxy = ProcessProxy::<NoOpProcess> {
            pid: watcher_pid,
            user_tx: watcher_user_tx,
            sys_tx: watcher_sys_tx,
            dead_letter: None,
            registry: registry.clone(),
            state: SharedProcessState::new(),
        };
        registry
            .register(watcher_pid, watcher_proxy.into(), None, Origin::TopLevel)
            .await
            .expect("a new registry is open");

        let (args, sys_tx) = loop_args(
            registry,
            PendingNeverIdleDriver,
            Some(Duration::from_millis(50)),
            Finalizer::default(),
        );
        let pid = args.pid;

        sys_tx
            .send(SystemSignal::Watch { watcher_pid })
            .await
            .expect("system channel must accept Watch before the loop starts");

        let loop_handle = tokio::spawn(lifecycle_loop(args));

        // Wait well past the configured 50 ms timeout — if the timer were still
        // armed, the loop would already be finished at this point.
        tokio::time::sleep(Duration::from_millis(150)).await;

        assert!(
            !loop_handle.is_finished(),
            "lifecycle_loop must not exit due to idle timeout when \
             supports_idle_timeout() returns false"
        );

        sys_tx
            .send(SystemSignal::Stop)
            .await
            .expect("system channel must accept Stop while the loop is running");
        loop_handle.await.expect("lifecycle_loop task panicked");

        let signal = watcher_sys_rx
            .recv()
            .await
            .expect("watcher must receive a Terminated signal after Stop");
        match signal {
            SystemSignal::Terminated { who, why } => {
                assert_eq!(who, pid, "Terminated.who must equal the target pid");
                assert_eq!(
                    why,
                    TerminatedReason::Stopped,
                    "expected TerminatedReason::Stopped, got {why:?}: \
                     idle timer must not have fired when supports_idle_timeout() is false"
                );
            }
            other => panic!("expected SystemSignal::Terminated, got {other:?}"),
        }
    }

    /// Waits forever for an event, and lets the idle timer run.
    struct PendingDriver;

    impl Driver<NoOpProcess> for PendingDriver {
        type Event = ();

        fn next(&mut self) -> impl Future<Output = Option<Self::Event>> + Send {
            std::future::pending()
        }

        async fn apply(
            &mut self,
            _state: &mut NoOpProcess,
            _ctx: &mut ProcessContext<NoOpProcess>,
            _ev: (),
        ) {
        }
    }

    /// Delivers an event at once, and panics while applying it.
    struct PanickingDriver;

    impl Driver<NoOpProcess> for PanickingDriver {
        type Event = ();

        async fn next(&mut self) -> Option<()> {
            Some(())
        }

        async fn apply(
            &mut self,
            _state: &mut NoOpProcess,
            _ctx: &mut ProcessContext<NoOpProcess>,
            _ev: (),
        ) {
            panic!("the handler panics");
        }
    }

    struct FlagOnFinalize(Arc<AtomicBool>);

    #[async_trait]
    impl Finalize for FlagOnFinalize {
        async fn finalize(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// Runs a loop over `driver` to its end, after sending it `signal` if one
    /// is given, and reports whether the loop finalized what was registered.
    async fn loop_finalized<D: Driver<NoOpProcess>>(
        driver: D,
        timeout: Option<Duration>,
        signal: Option<SystemSignal>,
    ) -> bool {
        let finalized = Arc::new(AtomicBool::new(false));
        let mut finalizer = Finalizer::default();
        finalizer.register(Box::new(FlagOnFinalize(finalized.clone())));
        let (args, sys_tx) = loop_args(ProcessRegistry::new(), driver, timeout, finalizer);

        if let Some(signal) = signal {
            sys_tx
                .send(signal)
                .await
                .expect("system channel must accept a signal before the loop starts");
        }
        tokio::spawn(lifecycle_loop(args))
            .await
            .expect("lifecycle_loop task panicked");

        finalized.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn lifecycle_loop_finalizes_on_stop() {
        assert!(loop_finalized(PendingDriver, None, Some(SystemSignal::Stop)).await);
    }

    #[tokio::test]
    async fn lifecycle_loop_finalizes_on_poison() {
        assert!(loop_finalized(PendingDriver, None, Some(SystemSignal::Poison)).await);
    }

    #[tokio::test]
    async fn lifecycle_loop_finalizes_on_idle_timeout() {
        assert!(loop_finalized(PendingDriver, Some(Duration::from_millis(10)), None).await);
    }

    #[tokio::test]
    async fn lifecycle_loop_finalizes_after_a_handler_panic() {
        assert!(loop_finalized(PanickingDriver, None, None).await);
    }

    // Regression: watch / unwatch must take &self, not &mut self.
    // If either method required exclusive access, this function would fail to
    // compile, catching the regression before any runtime test runs.
    #[allow(dead_code)]
    fn _assert_watch_unwatch_are_shared_ref(ctx: &ProcessContext<NoOpProcess>, pid: Pid) {
        // Calling these on a *shared* reference is the compile-time proof.
        let _w = ctx.watch(pid);
        let _u = ctx.unwatch(pid);
    }
}
