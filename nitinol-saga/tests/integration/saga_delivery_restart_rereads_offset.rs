//! A delivery partition that panics is not rebuilt.
//!
//! ```gherkin
//!   Scenario: a delivery partition that panics
//!     Given a running delivery partition
//!     When one of its loads panics
//!     Then the partition ends, and nothing polls in its place
//! ```
//!
//! A panic in a reader is a bug, and the partition it ended is not rebuilt in
//! place to read on as if it had not happened.
//!
//! The journal is left empty on purpose: with nothing to deliver, the host's
//! loads are its polls alone, so a load after the one that panicked could only
//! have come from a partition put back in its place.

use super::delivery;
use delivery::{
    delivery_id, delivery_system, partition_count, wait_until_loads, DeliverySaga,
    RecordingEventStore, RecordingOffsetStore, Triggered, TRIGGER_KEY,
};

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use nitinol_persistence::error::{AppendError, LoadError};
use nitinol_persistence::store::{EventStore, EventStream, InMemoryEventStore};
use nitinol_persistence::{AppendOutcome, AppendingEvent, LoadQuery};
use nitinol_saga::{SagaManagerProps, Subscription};

/// The delivery host's poll interval.
const POLL: Duration = Duration::from_millis(200);

/// The delivery host's load call that panics.
const FAILING_CALL: usize = 3;

/// A store that panics on the delivery host's `nth` load, and hands every call
/// to the recorder it wraps.
///
/// Counted over the host's own loads rather than over every call the store saw:
/// one journal carries the manager's source poller too, so a fault numbered
/// over all of them would end whichever consumer happened to ask third. A
/// host's load is the one naming the decision event type as a prefix, which is
/// the same thing [`RecordingEventStore`] reads its record of calls by.
#[derive(Clone)]
struct PanicOnHostLoad {
    inner: RecordingEventStore,
    nth: usize,
    host_loads: Arc<AtomicUsize>,
}

impl PanicOnHostLoad {
    fn new(inner: RecordingEventStore, nth: usize) -> Self {
        Self {
            inner,
            nth,
            host_loads: Arc::new(AtomicUsize::new(0)),
        }
    }
}

#[async_trait]
impl EventStore for PanicOnHostLoad {
    async fn append(
        &self,
        key: &str,
        events: Vec<AppendingEvent>,
    ) -> Result<AppendOutcome, AppendError> {
        self.inner.append(key, events).await
    }

    async fn load(&self, query: LoadQuery) -> Result<EventStream<'_>, LoadError> {
        let host_load = query.event_type_prefix.is_some();
        let nth = if host_load {
            self.host_loads.fetch_add(1, Ordering::SeqCst) + 1
        } else {
            0
        };
        // Handed on before the fault, so the call that ends the partition is
        // in the record the clauses below read.
        let loaded = self.inner.load(query).await;
        if host_load && nth == self.nth {
            panic!("the fixture store panics on the host's load call {nth}");
        }
        loaded
    }

    async fn head(&self) -> Result<Option<u64>, LoadError> {
        self.inner.head().await
    }
}

#[tokio::test]
async fn a_delivery_partition_that_panics_is_not_rebuilt() {
    // Given
    let recording = RecordingEventStore::new(InMemoryEventStore::default());
    let offsets = RecordingOffsetStore::new();
    let journal = PanicOnHostLoad::new(recording.clone(), FAILING_CALL);
    let system = delivery_system(&journal, &offsets).await;

    let _host = SagaManagerProps::<DeliverySaga>::new(|_| DeliverySaga)
        .observing::<Triggered>(Subscription::stream(TRIGGER_KEY))
        .with_delivery_id(delivery_id())
        .with_partitions(partition_count(1))
        .with_delivery_poll_interval(POLL)
        .spawn(&system)
        .await;

    wait_until_loads(&recording, 1, "the partition must start polling").await;

    // When: a later load panics
    wait_until_loads(
        &recording,
        FAILING_CALL,
        "the partition must poll up to the load that panics",
    )
    .await;

    // Then: nothing polls in the ended partition's place
    tokio::time::sleep(POLL * 3).await;
    let queries = recording.queries();
    assert_eq!(
        queries.len(),
        FAILING_CALL,
        "a delivery partition whose load panicked must not be rebuilt to poll again; \
         queries were {queries:?}"
    );
}
