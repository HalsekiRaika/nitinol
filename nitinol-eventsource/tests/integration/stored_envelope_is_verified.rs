//! What a replay and a projection do with a row whose envelope is not the one
//! its declaration states, and what recovery does with such a snapshot.
//!
//! ```gherkin
//!   Scenario: a row of another format
//!     Given a stream holding a row of the aggregate's event type whose content
//!          type is not the one the event's codec names
//!     When the aggregate is activated
//!     Then the replay stops rather than read the row
//!
//!   Scenario: a row of a newer revision
//!     Given a stream holding a row at a revision the declaration does not state
//!     When the aggregate is activated
//!     Then the replay stops rather than read the row
//!
//!   Scenario: a snapshot at an old revision
//!     Given a snapshot whose revision is not the one the snapshot value declares
//!     When the aggregate is activated
//!     Then the snapshot is treated as absent and the state is the one its
//!          events replay to
//!
//!   Scenario: a projection meets a row of another format
//!     Given a row of a subscribed type whose content type differs
//!     Then the projector is not handed it
//! ```
//!
//! Every mismatching row here carries a payload the declaration's codec reads
//! without complaint. A reader that decoded first, or never compared the
//! envelope, would read it as a sound row; only the comparison refuses it. Each
//! refusal has a positive control beside it, carrying the same payload under the
//! declared envelope, so a refusal cannot pass for a harness that reads nothing.
//!
//! The warning a stale snapshot is reported with is not observed here: nothing
//! in this crate's tests captures tracing output.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use nitinol_eventsource::system::EventSourceSystem;
use nitinol_eventsource::{
    codec::{Codec, Format, MediaType},
    Aggregate, AggregateProps, AggregateProxy, AskError, Decider, Decision, Event, ExecError,
    Latest, Never, ProjectionContext, ProjectionId, Projector, ProjectorProps, Query, Snapshot,
    Snapshotable,
};
use nitinol_persistence::provider::{CustomStore, PersistenceProvider, Store};
use nitinol_persistence::store::{
    Album, DeliveryMode, EventStore, InMemoryEventStore, InMemoryOffsetStore,
    InMemorySnapshotStore, Journal,
};
use nitinol_persistence::{
    AggregateId, AppendingEvent, EventType, Family, PersistedSnapshot, TypeName,
};
use nitinol_runtime::ProcessSystem;

/// A content type no codec in this file names.
const OTHER_FORMAT: MediaType = MediaType::new("application/cbor");

// Fixtures: event

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Incremented {
    by: u64,
}

impl Event for Incremented {
    const EVENT_TYPE: EventType =
        EventType::new(Family::new("envelope"), TypeName::new("Incremented"));

    type Codec = JsonCodec;
}

struct JsonCodec;

impl Format for JsonCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/json");
}

impl<E: Serialize + for<'de> Deserialize<'de>> Codec<E> for JsonCodec {
    type Error = serde_json::Error;

    fn encode(event: &E) -> Result<Bytes, Self::Error> {
        serde_json::to_vec(event).map(Bytes::from)
    }

    fn decode(payload: &[u8]) -> Result<E, Self::Error> {
        serde_json::from_slice(payload)
    }
}

// Fixtures: aggregates

#[derive(Default)]
struct Counter {
    value: u64,
}

impl Aggregate for Counter {
    type Event = Incremented;
    type Recover = Never;

    fn apply(&mut self, event: Incremented) {
        self.value += event.by;
    }
}

#[derive(Default)]
struct SnapshottedCounter {
    value: u64,
}

impl Aggregate for SnapshottedCounter {
    type Event = Incremented;
    type Recover = Latest;

    fn apply(&mut self, event: Incremented) {
        self.value += event.by;
    }
}

/// What a [`SnapshottedCounter`] is captured as, declared at a raised
/// revision so that a snapshot written at the first one is stale.
struct CounterSnapshot(u64);

impl Snapshot for CounterSnapshot {
    const SNAPSHOT_TYPE: EventType =
        EventType::new(Family::new("envelope"), TypeName::new("CounterSnapshot"));
    const REVISION: u32 = 2;

    type Codec = BigEndianU64;
}

impl Snapshotable for SnapshottedCounter {
    type Snapshot = CounterSnapshot;

    fn capture(&self) -> CounterSnapshot {
        CounterSnapshot(self.value)
    }

    fn recover(snapshot: CounterSnapshot) -> Self {
        Self { value: snapshot.0 }
    }
}

struct BigEndianU64;

#[derive(Debug, thiserror::Error)]
#[error("a snapshot payload is 8 bytes, got {0}")]
struct NotEightBytes(usize);

impl Format for BigEndianU64 {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<CounterSnapshot> for BigEndianU64 {
    type Error = NotEightBytes;

    fn encode(value: &CounterSnapshot) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(payload: &[u8]) -> Result<CounterSnapshot, Self::Error> {
        let bytes: [u8; 8] = payload
            .try_into()
            .map_err(|_| NotEightBytes(payload.len()))?;
        Ok(CounterSnapshot(u64::from_be_bytes(bytes)))
    }
}

// Fixtures: messages

struct Increment;
struct GetCount;

impl Decider<Increment> for Counter {
    type Output = ();
    type Rejection = std::convert::Infallible;

    fn decide(&self, _cmd: Increment) -> Decision<Incremented, (), Self::Rejection> {
        Decision::persist(vec![Incremented { by: 1 }]).output(())
    }
}

impl Query<GetCount> for Counter {
    type Response = u64;
    type Error = std::convert::Infallible;

    fn query(&self, _msg: GetCount) -> Result<u64, Self::Error> {
        Ok(self.value)
    }
}

impl Query<GetCount> for SnapshottedCounter {
    type Response = u64;
    type Error = std::convert::Infallible;

    fn query(&self, _msg: GetCount) -> Result<u64, Self::Error> {
        Ok(self.value)
    }
}

// Helpers

async fn system_over<St: Store>(store: &St) -> EventSourceSystem<St> {
    EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(store.clone()))
        .build()
        .await
}

/// A row of `Incremented` stating `content_type` and `revision`, whose payload
/// the declaration's own codec reads.
fn incremented_row(
    sequence: u64,
    by: u64,
    content_type: MediaType,
    revision: u32,
) -> AppendingEvent {
    AppendingEvent {
        sequence,
        event_type: Incremented::EVENT_TYPE,
        content_type,
        revision,
        payload: <JsonCodec as Codec<Incremented>>::encode(&Incremented { by })
            .expect("the fixture event encodes"),
        occurred_at: jiff::Timestamp::now(),
    }
}

/// A row of `Incremented` stating exactly what the declaration states.
fn declared_row(sequence: u64, by: u64) -> AppendingEvent {
    incremented_row(sequence, by, JsonCodec::CONTENT_TYPE, Incremented::REVISION)
}

/// Block until the activation `proxy` addresses stops answering.
async fn await_stopped(proxy: &AggregateProxy<Counter>) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match proxy.exec(GetCount).await {
                Err(ExecError::Send(_)) => return,
                Ok(_) => tokio::task::yield_now().await,
                Err(e) => panic!("the query must not fail this way: {e:?}"),
            }
        }
    })
    .await
    .expect("an activation whose replay met a mismatching row must stop")
}

/// Given a stream holding `row`, When `Counter` is activated over it, Then the
/// activation stops and answers no command.
async fn assert_replay_stops_at(row: AppendingEvent, id: &str) {
    let store = Journal::from(InMemoryEventStore::default());
    let system = system_over(&store).await;
    let id = AggregateId::new(id);
    store
        .append(id.as_str(), vec![row])
        .await
        .expect("seeding the row succeeds");

    let spawned = AggregateProps::<Counter>::new(id.clone())
        .spawn(&system)
        .await;
    // Awaited on a reference of its own: the reference the spawn handed back
    // stays addressing the activation that stopped, which is what the command
    // below is sent to.
    await_stopped(&system.aggregate_proxy::<Counter>(id.clone())).await;

    let err = spawned
        .ask(Increment)
        .await
        .expect_err("an activation that met a mismatching row must not answer commands");
    assert!(
        matches!(err, AskError::Send(_)),
        "expected the stopped activation to be unreachable, got {err:?}"
    );
}

// Replay

/// Positive control for the two refusals below: the same payload under the
/// declared envelope is replayed.
#[tokio::test]
async fn a_row_stating_the_declared_envelope_is_replayed() {
    let store = Journal::from(InMemoryEventStore::default());
    let system = system_over(&store).await;
    let id = AggregateId::new("envelope-declared");
    store
        .append(id.as_str(), vec![declared_row(1, 7)])
        .await
        .expect("seeding the row succeeds");

    let proxy = AggregateProps::<Counter>::new(id).spawn(&system).await;

    assert_eq!(
        proxy
            .exec(GetCount)
            .await
            .expect("an activation over a sound stream answers"),
        7,
        "a row stating the declared content type and revision is replayed"
    );
}

#[tokio::test]
async fn a_row_of_another_content_type_stops_the_replay() {
    assert_replay_stops_at(
        incremented_row(1, 7, OTHER_FORMAT, Incremented::REVISION),
        "envelope-other-format",
    )
    .await;
}

#[tokio::test]
async fn a_row_of_a_newer_revision_stops_the_replay() {
    assert_replay_stops_at(
        incremented_row(1, 7, JsonCodec::CONTENT_TYPE, Incremented::REVISION + 1),
        "envelope-newer-revision",
    )
    .await;
}

// Snapshot

fn journal_and_snapshots() -> CustomStore<Album> {
    CustomStore::builder()
        .eventstore(InMemoryEventStore::default())
        .snapshot(InMemorySnapshotStore::default())
        .build()
}

/// What a `SnapshottedCounter` over three events adding up to 3 recovers to,
/// when its slot holds a snapshot at sequence 3 claiming the value 100 at
/// `revision`.
///
/// The two answers are told apart by the value alone: 100 is the snapshot's,
/// and 3 is what the events replay to.
async fn recovered_with_a_snapshot_at(revision: u32, id: &str) -> u64 {
    let store = journal_and_snapshots();
    let system = system_over(&store).await;
    let id = AggregateId::new(id);
    store
        .events()
        .append(
            id.as_str(),
            vec![declared_row(1, 1), declared_row(2, 1), declared_row(3, 1)],
        )
        .await
        .expect("seeding the events succeeds");
    system
        .snapshot_persistor()
        .await
        .save(PersistedSnapshot {
            aggregate_id: id.clone(),
            sequence: 3,
            payload: Bytes::from(100u64.to_be_bytes().to_vec()),
            created_at: jiff::Timestamp::now(),
            snapshot_type: CounterSnapshot::SNAPSHOT_TYPE.to_path(),
            content_type: BigEndianU64::CONTENT_TYPE.as_str().to_owned(),
            revision,
        })
        .await
        .expect("saving the snapshot succeeds");

    AggregateProps::<SnapshottedCounter>::new(id)
        .spawn(&system)
        .await
        .exec(GetCount)
        .await
        .expect("a recovered activation answers")
}

/// Positive control: the same snapshot at the declared revision is what the
/// activation recovers from.
#[tokio::test]
async fn a_snapshot_at_the_declared_revision_is_recovered_from() {
    assert_eq!(
        recovered_with_a_snapshot_at(CounterSnapshot::REVISION, "envelope-snapshot-current").await,
        100,
        "a snapshot stating the declared type, content type and revision is used"
    );
}

#[tokio::test]
async fn a_snapshot_at_an_old_revision_is_ignored_and_the_events_are_replayed() {
    assert_eq!(
        recovered_with_a_snapshot_at(CounterSnapshot::REVISION - 1, "envelope-snapshot-stale")
            .await,
        3,
        "a snapshot at a revision the declaration does not state is treated as absent: the \
         activation neither uses it nor fails, and its state is what every event replays to"
    );
}

// Projection

/// The values `project` was handed, in arrival order.
#[derive(Clone, Default)]
struct Recorded {
    seen: Arc<Mutex<Vec<u64>>>,
    notify: Arc<Notify>,
}

impl Recorded {
    fn seen(&self) -> Vec<u64> {
        self.seen
            .lock()
            .expect("the recorder mutex is never poisoned")
            .clone()
    }

    async fn wait_for(&self, expected: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let notified = self.notify.notified();
                if self.seen().len() >= expected {
                    return;
                }
                notified.await;
            }
        })
        .await
        .unwrap_or_else(|_| {
            panic!(
                "timed out waiting for {expected} projection(s); saw {:?}",
                self.seen()
            )
        });
    }
}

#[async_trait]
impl Projector<Incremented> for Recorded {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        event: Incremented,
        _ctx: &mut ProjectionContext<'_, ()>,
    ) -> Result<(), Self::Error> {
        self.seen
            .lock()
            .expect("the recorder mutex is never poisoned")
            .push(event.by);
        self.notify.notify_waiters();
        Ok(())
    }
}

/// The mismatching row comes first and a sound one after it. Under
/// at-most-once a failed row is passed over, so the projector does reach the
/// sound row; had the mismatching row been handed over, it would be the first
/// value recorded.
#[tokio::test]
async fn a_projector_is_not_handed_a_row_of_another_content_type() {
    let event_store = InMemoryEventStore::default();
    let system = system_over(
        &CustomStore::builder()
            .eventstore(event_store.clone())
            .projection_offsets(InMemoryOffsetStore::default())
            .build(),
    )
    .await;
    let source = AggregateId::new("envelope-projection-source");
    event_store
        .append(
            source.as_str(),
            vec![
                incremented_row(1, 13, OTHER_FORMAT, Incremented::REVISION),
                declared_row(2, 21),
            ],
        )
        .await
        .expect("seeding the rows succeeds");

    let recorded = Recorded::default();
    let produced = recorded.clone();
    let _proxy = ProjectorProps::new(ProjectionId::new("envelope-projection"), move || {
        produced.clone()
    })
    .with_event::<Incremented>()
    .delivery_mode(DeliveryMode::AtMostOnce)
    .catchup_from_aggregate(source)
    .spawn(&system)
    .await;

    recorded.wait_for(1).await;

    assert_eq!(
        recorded.seen(),
        vec![21],
        "the projector is handed the row stating the declared envelope and never the row \
         of another content type before it"
    );
}
