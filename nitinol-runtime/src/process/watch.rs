use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::ident::Pid;

/// Where a process is in its lifecycle, as read through
/// [`ProcessProxy::state`](crate::process::ProcessProxy::state).
///
/// A process moves through the states in order and never goes back. A
/// supervision restart is not a stop: the process stays `Running` through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ProcessState {
    /// The process has been spawned and its first `on_start` has not finished
    /// yet.
    Starting,
    /// `on_start` has finished and the process is handling messages.
    Running,
    /// The process has stopped handling messages and is shutting down: its
    /// `on_stop` runs (unless it was poisoned) and its children are stopped.
    /// Its mailbox is closed, so a `tell` or `ask` sent to it goes to the dead
    /// letters.
    Stopping,
    /// The process has finished shutting down and has left the registry.
    Stopped,
}

/// The one [`ProcessState`] a process and every clone of its proxy share.
#[derive(Clone)]
pub(crate) struct SharedProcessState(Arc<AtomicU8>);

impl SharedProcessState {
    pub(crate) fn new() -> Self {
        Self(Arc::new(AtomicU8::new(ProcessState::Starting as u8)))
    }

    pub(crate) fn load(&self) -> ProcessState {
        const STARTING: u8 = ProcessState::Starting as u8;
        const RUNNING: u8 = ProcessState::Running as u8;
        const STOPPING: u8 = ProcessState::Stopping as u8;
        const STOPPED: u8 = ProcessState::Stopped as u8;
        match self.0.load(Ordering::Acquire) {
            STARTING => ProcessState::Starting,
            RUNNING => ProcessState::Running,
            STOPPING => ProcessState::Stopping,
            STOPPED => ProcessState::Stopped,
            other => unreachable!(
                "SharedProcessState only ever stores a ProcessState discriminant, got {other}"
            ),
        }
    }

    pub(crate) fn store(&self, state: ProcessState) {
        self.0.store(state as u8, Ordering::Release);
    }
}

/// Notification delivered to a watcher when the watched process terminates.
#[derive(Debug, Clone, Copy)]
pub struct Terminated {
    /// The pid of the process that terminated.
    pub who: Pid,
    /// Why the process terminated.
    pub why: TerminatedReason,
}

/// Reason for a `Terminated` notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminatedReason {
    /// The process was stopped, through
    /// [`stop()`](crate::process::ProcessProxy::stop) or
    /// [`stop_self()`](crate::process::ProcessContext::stop_self), or its
    /// driver ran out of events.
    Stopped,
    /// The watched process did not exist when `watch()` was called.
    NotFound,
    /// The process stopped because it was idle for longer than its configured timeout.
    Timeout,
    /// The process ended without cleanup, through
    /// [`poison()`](crate::process::ProcessProxy::poison) or a panic in its task.
    Poisoned,
    /// The process ended because of a [`Failure`](crate::process::Failure) it
    /// declared with [`fail`](crate::process::ProcessContext::fail).
    Failed {
        /// Where the failure was declared.
        at: FailedAt,
        /// `true` for [`Failure::Unavailable`](crate::process::Failure::Unavailable),
        /// `false` for [`Failure::Corrupt`](crate::process::Failure::Corrupt).
        expected: bool,
        /// `true` when the process ended because its
        /// [`Restart`](crate::SupervisionStrategy::Restart) strategy had used
        /// up the restarts its [`RestartConfig`](crate::RestartConfig) allows.
        exhausted: bool,
    },
}

/// Where a process declared the [`Failure`](crate::process::Failure) it ended
/// with, as reported in [`TerminatedReason::Failed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedAt {
    /// In `on_start`, the first one or the one after a restart. A process
    /// that a failure in its first `on_start` ends never reaches
    /// [`ProcessState::Running`].
    Start,
    /// In a message handler, a driver's `apply` or `on_terminated`.
    Running,
    /// In `on_stop`, while the process was already stopping. The failure
    /// replaces a [`Stopped`](TerminatedReason::Stopped) or
    /// [`Timeout`](TerminatedReason::Timeout) end.
    Stop,
}

/// Internal message routed through DeadLetter to trigger `Terminated{NotFound}`.
///
/// When `ctx.watch(pid)` finds that `pid` is absent from the registry, this
/// request is wrapped in a `DeadLetterEnvelope` and sent to `DeadLetterProcess`.
/// The process detects the type, looks up the watcher, and sends back
/// `SystemSignal::Terminated { why: NotFound }`.
pub(crate) struct WatchRequest {
    pub(crate) watched: Pid,
    pub(crate) watcher: Pid,
}
