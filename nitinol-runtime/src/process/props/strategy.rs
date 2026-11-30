use std::time::Duration;

use crate::error::ConfigError;

/// Payload of [`SupervisionStrategy::Restart`]. Fields are private to prevent
/// external code from bypassing [`SupervisionStrategy::restart`] validation
/// (which rejects `Duration::ZERO`).
///
/// A restart is counted at the time of the failure, before any
/// [`retry_after`](crate::process::Failure::Unavailable::retry_after) wait, so
/// the limit is on how often the process fails within the window. Failures
/// spaced further apart than [`within`](Self::within), as they are when every
/// `retry_after` is longer than it, never use up the restarts; make `within`
/// longer than `retry_after` for the limit to apply.
#[derive(Debug, Clone)]
pub struct RestartConfig {
    max_retries: u32,
    within: Duration,
}

impl RestartConfig {
    pub(crate) fn new(max_retries: u32, within: Duration) -> Self {
        Self {
            max_retries,
            within,
        }
    }

    /// Returns the number of restarts allowed within the window
    /// [`within`](Self::within).
    pub fn max_retries(&self) -> u32 {
        self.max_retries
    }

    /// Returns the length of the window over which restarts are counted.
    pub fn within(&self) -> Duration {
        self.within
    }
}

/// Recovery policy applied when a process declares a
/// [`Failure`](crate::process::Failure) with
/// [`ProcessContext::fail`](crate::process::ProcessContext::fail) from
/// `on_start`, a handler, `on_terminated` or a driver's `apply`.
///
/// A handler's [`Receive::Error`](crate::process::Receive::Error) is a reply
/// to the caller and does not reach the strategy, and neither does a failure
/// declared in `on_stop`. A panic is not a failure: it poisons the process
/// whatever the strategy.
///
/// A process the strategy ends is reported as
/// [`TerminatedReason::Failed`](crate::TerminatedReason::Failed).
///
/// Constructed via the smart constructors [`Self::stop`], [`Self::resume`],
/// and [`Self::restart`].
#[derive(Debug, Clone)]
pub enum SupervisionStrategy {
    /// Stop the process: it runs `on_stop` and ends.
    Stop,
    /// Rebuild the process: run `on_stop`, stop its children, wait the
    /// failure's `retry_after` if it has one, then build a new state from the
    /// producer and run its `on_start`. Once the failures within the window
    /// exceed the limit, end the process at once instead, reported with
    /// `exhausted: true`.
    Restart(RestartConfig),
    /// Log an [`Unavailable`](crate::process::Failure::Unavailable) failure
    /// and go on with later messages. A
    /// [`Corrupt`](crate::process::Failure::Corrupt) failure is not resumed:
    /// the process ends as under `Stop`.
    Resume,
}

impl SupervisionStrategy {
    /// Stop on a failure (run `on_stop`, no restart).
    pub fn stop() -> Self {
        Self::Stop
    }

    /// Log an `Unavailable` failure and keep processing subsequent messages;
    /// stop on a `Corrupt` one.
    pub fn resume() -> Self {
        Self::Resume
    }

    /// Restart up to `max_retries` times within the rolling window `within`.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::InvalidRestartWithin`] if `within` is zero.
    pub fn restart(max_retries: u32, within: Duration) -> Result<Self, ConfigError> {
        if within.is_zero() {
            return Err(ConfigError::InvalidRestartWithin);
        }
        Ok(Self::Restart(RestartConfig::new(max_retries, within)))
    }
}
