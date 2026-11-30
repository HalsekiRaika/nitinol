use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

use crate::process::props::SupervisionStrategy;
use crate::process::{FailedAt, Failure, Process, TerminatedReason};

pub(crate) struct SupervisionConfig<P: Process> {
    pub(crate) producer: Box<dyn Fn() -> P + Send + Sync>,
    pub(crate) strategy: SupervisionStrategy,
}

/// Sliding-window restart counter.
///
/// Tracks restart timestamps in a `VecDeque`. On each call to
/// `should_restart`, timestamps outside the window are pruned first.
/// A restart is allowed when the in-window count is still below `max_retries`.
///
/// The clock is tokio's, the one `retry_after` is waited on, so the window
/// and the wait are measured alike, on a paused clock too.
pub(crate) struct RestartTracker {
    timestamps: VecDeque<Instant>,
}

impl RestartTracker {
    pub(crate) fn new() -> Self {
        Self {
            timestamps: VecDeque::new(),
        }
    }

    /// Returns `true` and records the restart if the rate limit is not exceeded.
    /// Returns `false` when the limit has been reached (caller should stop).
    pub(crate) fn should_restart(&mut self, max_retries: u32, within: Duration) -> bool {
        let now = Instant::now();
        let cutoff = now - within;
        self.timestamps.retain(|&t| t > cutoff);
        self.timestamps.push_back(now);
        (self.timestamps.len() as u32) <= max_retries
    }
}

/// What the lifecycle does about a failure the strategy applies to.
pub(crate) enum Recovery {
    /// Go on with the same state.
    Continue,
    /// Rebuild the state, after `retry_after` if there is one.
    Restart { retry_after: Option<Duration> },
    /// End the process with this reason.
    End(TerminatedReason),
}

/// Logs `failure`, declared at `at`, and decides what `strategy` does about
/// it. A restart is counted in `restarts` here, at the time of the failure.
pub(crate) fn supervise(
    failure: Failure,
    at: FailedAt,
    strategy: &SupervisionStrategy,
    restarts: &mut RestartTracker,
) -> Recovery {
    log(&failure, at);
    let expected = failure.is_expected();
    match (strategy, failure) {
        (SupervisionStrategy::Resume, Failure::Unavailable { .. }) => Recovery::Continue,
        // Resume would go on with a state that cannot be trusted.
        (SupervisionStrategy::Resume, Failure::Corrupt { .. }) | (SupervisionStrategy::Stop, _) => {
            Recovery::End(TerminatedReason::Failed {
                at,
                expected,
                exhausted: false,
            })
        }
        (SupervisionStrategy::Restart(config), failure) => {
            if restarts.should_restart(config.max_retries(), config.within()) {
                let retry_after = match failure {
                    Failure::Unavailable { retry_after, .. } => retry_after,
                    Failure::Corrupt { .. } => None,
                };
                Recovery::Restart { retry_after }
            } else {
                Recovery::End(TerminatedReason::Failed {
                    at,
                    expected,
                    exhausted: true,
                })
            }
        }
    }
}

/// A failure declared in `on_stop`. The process is already stopping, so no
/// strategy applies to it; it only changes how a plain stop is reported.
pub(crate) struct StopFailure {
    expected: bool,
}

impl StopFailure {
    /// Logs `failure` and keeps what the report needs from it.
    pub(crate) fn new(failure: Failure) -> Self {
        log(&failure, FailedAt::Stop);
        Self {
            expected: failure.is_expected(),
        }
    }

    /// The reason a process that was ending with `end` reports instead. Only
    /// a `Stopped` or `Timeout` end is replaced: an end that is already
    /// `Failed` or `Poisoned` says more about the process than its `on_stop`.
    pub(crate) fn report(self, end: TerminatedReason) -> TerminatedReason {
        match end {
            TerminatedReason::Stopped | TerminatedReason::Timeout => TerminatedReason::Failed {
                at: FailedAt::Stop,
                expected: self.expected,
                exhausted: false,
            },
            end => end,
        }
    }
}

fn log(failure: &Failure, at: FailedAt) {
    match failure {
        Failure::Unavailable {
            source,
            retry_after,
        } => tracing::warn!(?at, ?retry_after, source = %source, "process is unavailable"),
        Failure::Corrupt { source } => {
            tracing::error!(?at, source = %source, "process state is corrupt")
        }
    }
}
