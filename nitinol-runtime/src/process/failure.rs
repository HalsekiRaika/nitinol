use std::time::Duration;

use crate::error::BoxError;

/// A process's declaration that it cannot go on as it is, made with
/// [`ProcessContext::fail`](crate::process::ProcessContext::fail).
///
/// A `Failure` is addressed to the process's supervisor, not to whoever sent
/// the message. It states whether the process itself can continue, and it is
/// the input of the process's
/// [`SupervisionStrategy`](crate::SupervisionStrategy); if it ends the
/// process, watchers receive it as
/// [`TerminatedReason::Failed`](crate::TerminatedReason::Failed). The caller
/// of an `ask` plays no part in it. This is what sets it apart from a
/// handler's [`Receive::Error`](crate::process::Receive::Error), which is the
/// answer to the caller about one request, after which the process handles
/// its next message as usual. A `Failure` is neither an alias nor an extension
/// of that error.
///
/// The `source` is logged by the runtime inside the process's `process` span:
/// as `WARN` for `Unavailable`, as `ERROR` for `Corrupt`. It does not travel
/// with [`Terminated`](crate::Terminated).
#[derive(Debug)]
pub enum Failure {
    /// An expected failure: the state is sound, but something the process
    /// depends on is not there, so it cannot make progress for now.
    ///
    /// Under [`Restart`](crate::SupervisionStrategy::Restart), the rebuild
    /// waits `retry_after`. The wait is not a state of its own: the process's
    /// [`ProcessState`](crate::ProcessState) stays what it was when the failure
    /// happened, so a process that fails in its first `on_start` reads
    /// `Starting` throughout the wait, and one that fails while running reads
    /// `Running`. Restarts are counted when the failure happens, so
    /// with a `retry_after` longer than the restart window
    /// ([`RestartConfig::within`](crate::RestartConfig::within)) the failures
    /// never fall in one window and the restarts are never used up.
    Unavailable {
        /// What the process depends on and found missing.
        source: BoxError,
        /// How long to wait before the process is rebuilt under `Restart`.
        /// `None` rebuilds it at once.
        retry_after: Option<Duration>,
    },
    /// An invariant of the state is broken, so the state cannot be trusted.
    ///
    /// [`Resume`](crate::SupervisionStrategy::Resume) does not accept it: the
    /// process ends as under [`Stop`](crate::SupervisionStrategy::Stop).
    Corrupt {
        /// The invariant that was found broken.
        source: BoxError,
    },
}

impl Failure {
    /// Whether this is the expected kind, [`Failure::Unavailable`].
    pub(crate) fn is_expected(&self) -> bool {
        matches!(self, Self::Unavailable { .. })
    }
}
