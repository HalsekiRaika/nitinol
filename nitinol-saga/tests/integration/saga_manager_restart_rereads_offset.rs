//! A source partition that panics takes its manager down with it.
//!
//! ```gherkin
//!   Scenario: a source partition that panics ends its manager
//!     Given a running source partition of a manager
//!     When a read of its source panics
//!     Then the manager ends, failed as for a bug rather than an outage
//!     And nothing reads the source again
//! ```
//!
//! A panic in a reader is a bug. The partition it ended is not rebuilt, and a
//! manager left running without it would pass over that partition's records
//! without a word, so the manager ends as well, where it can be seen.
//!
//! The source is left empty on purpose: with nothing to correlate no instance
//! is started, so the reads of the source are the partition's alone.

use super::delivery;
use super::manager_offsets;
use delivery::{delivery_system, RecordingOffsetStore, FIXTURE_LOCK, PROBE_TIMEOUT};
use manager_offsets::{
    handled, made, quiet, spawn_offset_saga, wait_until_gone, wait_until_reads, SourceJournal,
};

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nitinol_runtime::ident::Pid;
use nitinol_runtime::process::{Process, ProcessContext};
use nitinol_runtime::{FailedAt, IdleTimeout, ProcessSystem, Props, Terminated, TerminatedReason};
use nitinol_saga::Subscription;

const SOURCE: &str = "manager-partition-panic-orders";

/// Slow enough that the watcher below has its watch in well before the read
/// that ends the partition.
const POLL: Duration = Duration::from_millis(200);

/// The read of the source that panics.
const FAILING_READ: usize = 3;

/// Why the watched process ended, once it has.
type Ended = Arc<Mutex<Option<TerminatedReason>>>;

/// Watches one process from its start and keeps why it ended.
struct EndWatcher {
    target: Pid,
    ended: Ended,
}

impl Process for EndWatcher {
    async fn on_start(&mut self, ctx: &mut ProcessContext<Self>) {
        ctx.watch(self.target).await;
    }

    async fn on_terminated(&mut self, terminated: Terminated, _ctx: &mut ProcessContext<Self>) {
        if terminated.who == self.target {
            *self.ended.lock().expect(FIXTURE_LOCK) = Some(terminated.why);
        }
    }
}

async fn watch_end_of(ps: &ProcessSystem, target: Pid) -> Ended {
    let ended: Ended = Arc::new(Mutex::new(None));
    let watching = Arc::clone(&ended);
    ps.spawn(
        Props::new(move || EndWatcher {
            target,
            ended: Arc::clone(&watching),
        })
        .with_idle_timeout(IdleTimeout::Persistent),
    )
    .await;
    ended
}

async fn wait_for_end(ended: &Ended, label: &str) -> TerminatedReason {
    let deadline = Instant::now() + PROBE_TIMEOUT;
    loop {
        if let Some(why) = *ended.lock().expect(FIXTURE_LOCK) {
            return why;
        }
        assert!(
            Instant::now() < deadline,
            "{label}: the watcher was told of no end"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_source_partition_that_panics_ends_its_manager() {
    // Given
    let journal = SourceJournal::panicking_on_load_of(SOURCE, FAILING_READ);
    let offsets = RecordingOffsetStore::new();
    let system = delivery_system(&journal, &offsets).await;
    let host = spawn_offset_saga(
        &system,
        Subscription::stream(SOURCE).with_poll_interval(POLL),
        quiet(),
        1,
        &handled(),
        &made(),
    )
    .await;
    let manager = host.manager().pid();
    let ended = watch_end_of(system.process_system(), manager).await;
    wait_until_reads(&journal, SOURCE, 1, "the partition must start reading").await;

    // When: a later read of the source panics
    wait_until_reads(
        &journal,
        SOURCE,
        FAILING_READ,
        "the partition must read up to the read that panics",
    )
    .await;

    // Then: the manager ends, failed as for a bug
    wait_until_gone(
        system.process_system(),
        manager,
        "the manager whose source partition panicked must end",
    )
    .await;
    assert_eq!(
        wait_for_end(&ended, "the manager's end must reach its watcher").await,
        TerminatedReason::Failed {
            at: FailedAt::Running,
            expected: false,
            exhausted: false,
        },
        "a manager whose source partition panicked ends failed while running, as for a bug \
         rather than an outage"
    );

    // And: nothing reads the source again
    tokio::time::sleep(POLL * 3).await;
    let asked_from = journal.asked_from(SOURCE);
    assert_eq!(
        asked_from.len(),
        FAILING_READ,
        "no partition may be rebuilt to read the source after the read that panicked; \
         asked from {asked_from:?}"
    );
}
