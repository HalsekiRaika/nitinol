use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use tokio::sync::Notify;

use nitinol_eventsource::system::EventSourceSystem;
use nitinol_eventsource::{
    codec::{Codec, Format, MediaType},
    Event, ProjectionContext, ProjectionId, Projector, ProjectorProps,
};
use nitinol_persistence::provider::{CustomStore, PersistenceProvider};
use nitinol_persistence::store::{EventStore, InMemoryEventStore, InMemoryOffsetStore};
use nitinol_persistence::{AggregateId, AppendingEvent, EventType, Family, TypeName};
use nitinol_runtime::ProcessSystem;

#[derive(Clone)]
struct Counted;

impl Event for Counted {
    const EVENT_TYPE: EventType = EventType::new(Family::new(""), TypeName::new("Counted"));

    type Codec = UnitCodec;
}

#[derive(Clone)]
struct Labeled;

impl Event for Labeled {
    const EVENT_TYPE: EventType = EventType::new(Family::new(""), TypeName::new("Labeled"));

    type Codec = UnitCodec;
}

struct UnitCodec;

impl Format for UnitCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Counted> for UnitCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Counted) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Counted, Self::Error> {
        Ok(Counted)
    }
}

impl Codec<Labeled> for UnitCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Labeled) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Labeled, Self::Error> {
        Ok(Labeled)
    }
}

struct TrackingProjector {
    /// Incremented on every Counted project() call.
    count: Arc<AtomicUsize>,
    /// Incremented on every Labeled project() call.
    label_count: Arc<AtomicUsize>,
    /// Notified on every project() call (either event type).
    notify: Arc<Notify>,
    /// Stores the projection_id seen in the most recent project() call.
    last_projection_id: Arc<Mutex<Option<ProjectionId>>>,
    /// Stores the current_sequence seen in the most recent project() call.
    last_sequence: Arc<AtomicUsize>,
}

#[async_trait]
impl Projector<Counted> for TrackingProjector {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        _event: Counted,
        ctx: &mut ProjectionContext<'_, ()>,
    ) -> Result<(), Self::Error> {
        *self.last_projection_id.lock().expect(
            "last_projection_id mutex is only locked by this projector and never poisoned",
        ) = Some(ctx.projection_id().clone());
        self.last_sequence
            .store(ctx.current_sequence() as usize, Ordering::SeqCst);
        self.count.fetch_add(1, Ordering::SeqCst);
        self.notify.notify_one();
        Ok(())
    }
}

#[async_trait]
impl Projector<Labeled> for TrackingProjector {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        _event: Labeled,
        ctx: &mut ProjectionContext<'_, ()>,
    ) -> Result<(), Self::Error> {
        *self.last_projection_id.lock().expect(
            "last_projection_id mutex is only locked by this projector and never poisoned",
        ) = Some(ctx.projection_id().clone());
        self.last_sequence
            .store(ctx.current_sequence() as usize, Ordering::SeqCst);
        self.label_count.fetch_add(1, Ordering::SeqCst);
        self.notify.notify_one();
        Ok(())
    }
}

/// Shared observation handles wired into a [`TrackingProjector`], in order:
/// `count` (Counted), `label_count` (Labeled), `notify`, `last_projection_id`,
/// `last_sequence`.
type TrackingState = (
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    Arc<Notify>,
    Arc<Mutex<Option<ProjectionId>>>,
    Arc<AtomicUsize>,
);

fn make_tracking_state() -> TrackingState {
    (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(Notify::new()),
        Arc::new(Mutex::new(None)),
        Arc::new(AtomicUsize::new(0)),
    )
}

async fn append_counted(store: &InMemoryEventStore, agg_id: &AggregateId, sequence: u64) {
    store
        .append(
            agg_id.as_str(),
            vec![AppendingEvent::of::<Counted>(
                sequence,
                Bytes::new(),
                jiff::Timestamp::now(),
            )],
        )
        .await
        .expect("append must succeed");
}

async fn append_labeled(store: &InMemoryEventStore, agg_id: &AggregateId, sequence: u64) {
    store
        .append(
            agg_id.as_str(),
            vec![AppendingEvent::of::<Labeled>(
                sequence,
                Bytes::new(),
                jiff::Timestamp::now(),
            )],
        )
        .await
        .expect("append must succeed");
}

async fn wait_for_count(counter: &Arc<AtomicUsize>, notify: &Arc<Notify>, expected: usize) {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let notified = notify.notified();
            if counter.load(Ordering::SeqCst) >= expected {
                return;
            }
            notified.await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {expected} project() calls"));
}

#[tokio::test]
async fn projector_single_event_type_project_called_during_catchup() {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-single-agg");

    append_counted(&event_store, &agg_id, 1).await;

    let (count, _lc, notify, _pid, _seq) = make_tracking_state();
    let count_c = Arc::clone(&count);
    let notify_c = Arc::clone(&notify);

    let _proxy = ProjectorProps::new(ProjectionId::new("proj-single"), move || {
        TrackingProjector {
            count: Arc::clone(&count_c),
            label_count: Arc::new(AtomicUsize::new(0)),
            notify: Arc::clone(&notify_c),
            last_projection_id: Arc::new(Mutex::new(None)),
            last_sequence: Arc::new(AtomicUsize::new(0)),
        }
    })
    .with_event::<Counted>()
    .catchup_from_aggregate(agg_id)
    .spawn(&system)
    .await;

    wait_for_count(&count, &notify, 1).await;
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "project(Counted) must be called exactly once for the one stored event"
    );
}

#[tokio::test]
async fn projector_context_provides_correct_projection_id() {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-ctx-id-agg");
    let projection_id = ProjectionId::new("my-projection");

    append_counted(&event_store, &agg_id, 1).await;

    let (_count, _lc, notify, last_pid, _seq) = make_tracking_state();
    let count = Arc::new(AtomicUsize::new(0));
    let count_c = Arc::clone(&count);
    let notify_c = Arc::clone(&notify);
    let last_pid_c = Arc::clone(&last_pid);

    let _proxy = ProjectorProps::new(projection_id.clone(), move || TrackingProjector {
        count: Arc::clone(&count_c),
        label_count: Arc::new(AtomicUsize::new(0)),
        notify: Arc::clone(&notify_c),
        last_projection_id: Arc::clone(&last_pid_c),
        last_sequence: Arc::new(AtomicUsize::new(0)),
    })
    .with_event::<Counted>()
    .catchup_from_aggregate(agg_id)
    .spawn(&system)
    .await;

    wait_for_count(&count, &notify, 1).await;

    let seen = last_pid
        .lock()
        .expect("last_projection_id mutex is not poisoned; the projector never panics")
        .clone();
    assert_eq!(
        seen,
        Some(projection_id),
        "ctx.projection_id() must return the projection_id configured in ProjectorProps"
    );
}

#[tokio::test]
async fn projector_context_provides_current_sequence() {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-ctx-seq-agg");

    for seq in 1..=3 {
        append_counted(&event_store, &agg_id, seq).await;
    }

    let count = Arc::new(AtomicUsize::new(0));
    let notify = Arc::new(Notify::new());
    let last_seq = Arc::new(AtomicUsize::new(0));
    let count_c = Arc::clone(&count);
    let notify_c = Arc::clone(&notify);
    let last_seq_c = Arc::clone(&last_seq);

    let _proxy = ProjectorProps::new(ProjectionId::new("proj-ctx-seq"), move || {
        TrackingProjector {
            count: Arc::clone(&count_c),
            label_count: Arc::new(AtomicUsize::new(0)),
            notify: Arc::clone(&notify_c),
            last_projection_id: Arc::new(Mutex::new(None)),
            last_sequence: Arc::clone(&last_seq_c),
        }
    })
    .with_event::<Counted>()
    .catchup_from_aggregate(agg_id)
    .spawn(&system)
    .await;

    wait_for_count(&count, &notify, 3).await;

    assert_eq!(
        last_seq.load(Ordering::SeqCst),
        3,
        "ctx.current_sequence() for the last event must equal 3"
    );
}

#[tokio::test]
async fn projector_multiple_event_types_each_receives_correct_event() {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-multi-agg");

    append_counted(&event_store, &agg_id, 1).await;
    append_labeled(&event_store, &agg_id, 2).await;
    append_counted(&event_store, &agg_id, 3).await;

    let (count, label_count, notify, _pid, _seq) = make_tracking_state();
    let count_c = Arc::clone(&count);
    let lc_c = Arc::clone(&label_count);
    let notify_c = Arc::clone(&notify);

    let _proxy = ProjectorProps::new(ProjectionId::new("proj-multi"), move || TrackingProjector {
        count: Arc::clone(&count_c),
        label_count: Arc::clone(&lc_c),
        notify: Arc::clone(&notify_c),
        last_projection_id: Arc::new(Mutex::new(None)),
        last_sequence: Arc::new(AtomicUsize::new(0)),
    })
    .with_event::<Counted>()
    .with_event::<Labeled>()
    .catchup_from_aggregate(agg_id)
    .spawn(&system)
    .await;

    wait_for_count(&count, &notify, 2).await;
    wait_for_count(&label_count, &notify, 1).await;

    assert_eq!(
        count.load(Ordering::SeqCst),
        2,
        "Projector<Counted>::project() must be called twice"
    );
    assert_eq!(
        label_count.load(Ordering::SeqCst),
        1,
        "Projector<Labeled>::project() must be called once"
    );
}

#[tokio::test]
async fn projector_live_event_is_projected_after_catchup() {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-live-agg");
    let projection_id = ProjectionId::new("proj-live");

    let count = Arc::new(AtomicUsize::new(0));
    let notify = Arc::new(Notify::new());
    let count_c = Arc::clone(&count);
    let notify_c = Arc::clone(&notify);

    let _proxy = ProjectorProps::new(projection_id, move || TrackingProjector {
        count: Arc::clone(&count_c),
        label_count: Arc::new(AtomicUsize::new(0)),
        notify: Arc::clone(&notify_c),
        last_projection_id: Arc::new(Mutex::new(None)),
        last_sequence: Arc::new(AtomicUsize::new(0)),
    })
    .with_event::<Counted>()
    .catchup_from_aggregate(agg_id.clone())
    .spawn(&system)
    .await;

    append_counted(&event_store, &agg_id, 1).await;

    wait_for_count(&count, &notify, 1).await;
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "Projector<Counted>::project() must be called once for the live event"
    );
}

/// Given a stream holding a row of a neighbouring declaration ahead of a row of
/// the registered one, When the projector catches up, Then only the registered
/// declaration reaches `project`.
///
/// `Counted.Created` is a declaration of family `Counted` — a path beneath
/// `Counted::EVENT_TYPE`, and a different type. Dispatch is identity: a row
/// answers to the one declaration whose path it carries, so a handler selected
/// by prefix or by a family-only key would project a payload its codec cannot
/// read.
///
/// The neighbouring row is appended *first* so the assertion is settled rather
/// than timed: by the time `project` has run for the registered row at sequence
/// 2, the projector has already passed over sequence 1.
#[tokio::test]
async fn projector_dispatches_on_the_declaration_a_row_carries_and_not_its_descendants() {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-identity-dispatch-agg");

    event_store
        .append(
            agg_id.as_str(),
            vec![AppendingEvent {
                sequence: 1,
                event_type: EventType::new(Family::new("Counted"), TypeName::new("Created")),
                content_type: MediaType::new("application/octet-stream"),
                revision: 1,
                payload: Bytes::new(),
                occurred_at: jiff::Timestamp::now(),
            }],
        )
        .await
        .expect("append must succeed");
    append_counted(&event_store, &agg_id, 2).await;

    let count = Arc::new(AtomicUsize::new(0));
    let notify = Arc::new(Notify::new());
    let count_c = Arc::clone(&count);
    let notify_c = Arc::clone(&notify);

    let _proxy = ProjectorProps::new(ProjectionId::new("proj-identity-dispatch"), move || {
        TrackingProjector {
            count: Arc::clone(&count_c),
            label_count: Arc::new(AtomicUsize::new(0)),
            notify: Arc::clone(&notify_c),
            last_projection_id: Arc::new(Mutex::new(None)),
            last_sequence: Arc::new(AtomicUsize::new(0)),
        }
    })
    .with_event::<Counted>()
    .catchup_from_aggregate(agg_id)
    .spawn(&system)
    .await;

    wait_for_count(&count, &notify, 1).await;
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "project(Counted) must run for the row carrying `Counted` and for no other declaration — \
         the row of `Counted.Created` the projector had already passed over is not a Counted"
    );
}

/// A declaration no projector in this file registers, and that nothing in this
/// binary declares.
const UNDECLARED: EventType = EventType::new(Family::new(""), TypeName::new("Undeclared"));

/// Records which handler ran for which stream sequence, in the order they ran.
struct RecordingProjector {
    seen: Arc<Mutex<Vec<(&'static str, u64)>>>,
    notify: Arc<Notify>,
}

impl RecordingProjector {
    fn record(&self, handler: &'static str, ctx: &ProjectionContext<'_, ()>) {
        self.seen
            .lock()
            .expect("the record is only locked by this projector and the test, neither of which panics while holding it")
            .push((handler, ctx.current_sequence()));
        self.notify.notify_one();
    }
}

#[async_trait]
impl Projector<Counted> for RecordingProjector {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        _event: Counted,
        ctx: &mut ProjectionContext<'_, ()>,
    ) -> Result<(), Self::Error> {
        self.record("Counted", ctx);
        Ok(())
    }
}

#[async_trait]
impl Projector<Labeled> for RecordingProjector {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        _event: Labeled,
        ctx: &mut ProjectionContext<'_, ()>,
    ) -> Result<(), Self::Error> {
        self.record("Labeled", ctx);
        Ok(())
    }
}

async fn append_undeclared(store: &InMemoryEventStore, agg_id: &AggregateId, sequence: u64) {
    store
        .append(
            agg_id.as_str(),
            vec![AppendingEvent {
                sequence,
                event_type: UNDECLARED,
                content_type: MediaType::new("application/octet-stream"),
                revision: 1,
                payload: Bytes::from_static(b"no handler reads this"),
                occurred_at: jiff::Timestamp::now(),
            }],
        )
        .await
        .expect("append must succeed");
}

/// Appends the interleaving both dispatch clauses below judge: undeclared,
/// Counted, Labeled, undeclared, Counted at sequences 1 to 5.
async fn append_interleaved(store: &InMemoryEventStore, agg_id: &AggregateId) {
    append_undeclared(store, agg_id, 1).await;
    append_counted(store, agg_id, 2).await;
    append_labeled(store, agg_id, 3).await;
    append_undeclared(store, agg_id, 4).await;
    append_counted(store, agg_id, 5).await;
}

async fn wait_for_records(
    seen: &Arc<Mutex<Vec<(&'static str, u64)>>>,
    notify: &Arc<Notify>,
    expected: usize,
) -> Vec<(&'static str, u64)> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let notified = notify.notified();
            let recorded = seen
                .lock()
                .expect("the record is not poisoned; the projector never panics")
                .clone();
            if recorded.len() >= expected {
                return recorded;
            }
            notified.await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {expected} project() calls"))
}

/// The rows of every declared type reach their own handler, and the rows of a
/// type no handler declares reach none.
const DISPATCHED: [(&str, u64); 3] = [("Counted", 2), ("Labeled", 3), ("Counted", 5)];

/// Given a stream interleaving rows of two registered declarations with rows
/// of a declaration no handler names, When the projector catches up, Then each
/// registered row reaches the handler of its own type and the others reach
/// none.
///
/// The last row is a registered one, so the assertion is settled rather than
/// timed: rows are projected in order, so by the time `project` has run for
/// sequence 5 every row before it has been dispatched or passed over.
#[tokio::test]
async fn projector_with_several_handlers_dispatches_each_row_to_its_type_and_ignores_undeclared_rows(
) {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-table-catchup-agg");

    append_interleaved(&event_store, &agg_id).await;

    let seen = Arc::new(Mutex::new(Vec::new()));
    let notify = Arc::new(Notify::new());
    let seen_c = Arc::clone(&seen);
    let notify_c = Arc::clone(&notify);

    let _proxy = ProjectorProps::new(ProjectionId::new("proj-table-catchup"), move || {
        RecordingProjector {
            seen: Arc::clone(&seen_c),
            notify: Arc::clone(&notify_c),
        }
    })
    .with_event::<Counted>()
    .with_event::<Labeled>()
    .catchup_from_aggregate(agg_id)
    .spawn(&system)
    .await;

    assert_eq!(
        wait_for_records(&seen, &notify, DISPATCHED.len()).await,
        DISPATCHED,
        "each declared row reaches its own type's handler, in order, and the rows of the \
         undeclared type at sequences 1 and 4 reach no handler"
    );
}

/// The same interleaving, appended after the projector is running, so the rows
/// reach it live rather than during catch-up.
#[tokio::test]
async fn projector_with_several_handlers_dispatches_live_rows_to_their_type_and_ignores_undeclared_rows(
) {
    let event_store = InMemoryEventStore::default();
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(event_store.clone())
                .projection_offsets(offset_store.clone())
                .build(),
        ))
        .build()
        .await;
    let agg_id = AggregateId::new("proj-table-live-agg");

    let seen = Arc::new(Mutex::new(Vec::new()));
    let notify = Arc::new(Notify::new());
    let seen_c = Arc::clone(&seen);
    let notify_c = Arc::clone(&notify);

    let _proxy = ProjectorProps::new(ProjectionId::new("proj-table-live"), move || {
        RecordingProjector {
            seen: Arc::clone(&seen_c),
            notify: Arc::clone(&notify_c),
        }
    })
    .with_event::<Counted>()
    .with_event::<Labeled>()
    .catchup_from_aggregate(agg_id.clone())
    .spawn(&system)
    .await;

    append_interleaved(&event_store, &agg_id).await;

    assert_eq!(
        wait_for_records(&seen, &notify, DISPATCHED.len()).await,
        DISPATCHED,
        "each declared row appended live reaches its own type's handler, in order, and the rows \
         of the undeclared type at sequences 1 and 4 reach no handler"
    );
}
