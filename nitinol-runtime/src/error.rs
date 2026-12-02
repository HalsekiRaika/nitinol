//! Errors returned by the runtime's operations.
//!
//! - [`SendError`] is returned when
//!   [`tell`](crate::process::ProcessProxy::tell) or
//!   [`stop`](crate::process::ProcessProxy::stop) finds the process already
//!   stopped.
//! - [`AskError`] is returned when [`ask`](crate::process::ProcessProxy::ask)
//!   cannot deliver the message or gets no reply, or when the handler answers
//!   with its [`Receive::Error`](crate::process::Receive::Error). That error is
//!   the asker's only: it does not reach the process's
//!   [`SupervisionStrategy`](crate::SupervisionStrategy).
//! - [`SpawnError`] is returned when a [`StreamProps`](crate::StreamProps) is
//!   spawned for a topic that already has a stream.
//! - [`StashError`] is returned when
//!   [`ProcessContext::stash`](crate::process::ProcessContext::stash) finds the
//!   stash full.
//! - [`ConfigError`] is returned when a configuration value such as
//!   [`MailboxCapacity::bounded`](crate::MailboxCapacity::bounded) or
//!   [`SupervisionStrategy::restart`](crate::SupervisionStrategy::restart) is
//!   given an invalid argument.
//! - [`ShutdownTimeout`] is returned when
//!   [`Shutdown::shutdown_with_timeout`](crate::Shutdown::shutdown_with_timeout)
//!   runs out of time before every process has stopped.
//!
//! [`BoxError`] is not returned by an operation: it is the cause a process
//! gives when it declares a [`Failure`](crate::process::Failure).

use crate::ident::Pid;

/// Any error, boxed so it can be sent across tasks. The cause carried by a
/// [`Failure`](crate::process::Failure).
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// The error returned when a message or signal cannot be sent because the
/// process has already stopped.
#[derive(Debug, thiserror::Error)]
#[error("process already stopped")]
pub struct SendError;

/// The error returned by [`ask`](crate::process::ProcessProxy::ask) and
/// [`ask_with_timeout`](crate::process::ProcessProxy::ask_with_timeout) when
/// no successful reply arrives.
#[derive(Debug, thiserror::Error)]
pub enum AskError<E: std::error::Error> {
    /// The process stopped before the message was delivered; the message was
    /// sent to the dead letters.
    #[error("dead letter: no process at pid {destination}")]
    DeadLetter {
        /// The pid the message was addressed to.
        destination: Pid,
    },
    /// The process dropped the message without replying.
    #[error("process dropped reply")]
    ReplyDropped,
    /// No reply arrived within the time limit given to
    /// [`ask_with_timeout`](crate::process::ProcessProxy::ask_with_timeout).
    #[error("ask timed out: no reply from pid {destination}")]
    Timeout {
        /// The pid the message was addressed to.
        destination: Pid,
    },
    /// The handler returned an error.
    #[error(transparent)]
    Handler(E),
}

/// The error returned when a [`StreamProps`](crate::StreamProps) is spawned
/// for a topic that already has a stream.
#[derive(Debug, thiserror::Error)]
#[error("stream topic '{topic}' already registered")]
pub struct SpawnError {
    /// The topic that already has a stream.
    pub topic: String,
}

/// The error returned by
/// [`Shutdown::shutdown_with_timeout`](crate::Shutdown::shutdown_with_timeout)
/// when processes are still registered as the time runs out.
///
/// Nothing is forced: the system stays
/// [`ShuttingDown`](crate::SystemState::ShuttingDown), and a later
/// [`shutdown`](crate::Shutdown::shutdown) waits for the rest.
#[derive(Debug, thiserror::Error)]
#[error("shutdown timed out with {} process(es) still registered", remaining.len())]
pub struct ShutdownTimeout {
    /// Every process still registered, children included, apart from the
    /// system's own dead-letter processes.
    pub remaining: Vec<Pid>,
}

/// Errors surfaced by [`ProcessContext::stash`](crate::process::ProcessContext::stash).
#[derive(Debug, thiserror::Error)]
pub enum StashError {
    /// The stash buffer is at its configured capacity; the message was not
    /// stashed. For an `ask`-originated message the reply channel is dropped,
    /// so the caller observes [`AskError::ReplyDropped`].
    #[error("stash buffer is full")]
    Full,
}

/// Errors surfaced by smart constructors on configuration values like
/// `MailboxCapacity::bounded(0)` or `SupervisionStrategy::restart(_, ZERO)`.
///
/// Sharing a single error type across capacity and supervision smart
/// constructors keeps `?` composition uniform in `Props` builder chains.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// `*Capacity::bounded(0)` rejected: bounded capacity must be > 0 so a
    /// `NonZeroUsize` payload can be produced safely.
    #[error("bounded capacity must be > 0")]
    ZeroCapacity,
    /// `SupervisionStrategy::restart(_, Duration::ZERO)` rejected: the
    /// rate-limit window must be strictly positive.
    #[error("Restart `within` must be > 0")]
    InvalidRestartWithin,
}
