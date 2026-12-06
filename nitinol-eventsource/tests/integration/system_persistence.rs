//! The store an `EventSourceSystem` is built on, and the wiring that resolves
//! its slots.
//!
//! ```gherkin
//!   Scenario: aggregates land in the store the system was built on
//!     Given a system built on a persistence supplier
//!     When an aggregate is spawned and told to decide
//!     Then its events are in the store that supplier was configured with
//!
//!   Scenario: the snapshot persistor resolves the snapshot slot
//!     Given a system built on a store that supplies snapshots
//!     When a snapshot is saved through the persistor the system hands back
//!     Then it is in the store the supplier was configured with
//!
//!   Scenario: a system and its clone hand back one snapshot persistor
//!     Given a system that uses snapshots, and a clone of it
//!     When each is asked for a persistor without one being injected
//!     Then both handles name one process
//!     And what is saved through either is in the supplier's snapshot slot
//!
//!   Scenario: the projector resolves two slots at once
//!     Given a system built on a store that supplies projection offsets
//!     When a projector wired from the system catches up
//!     Then it read the store's journal
//!     And it recorded its position in the store's projection slot
//!
//!   Scenario: the contingent system reaches the store's journal
//!     Given a system built on a store that supplies every slot
//!     When it is turned into a contingent system
//!     Then an aggregate spawned on the original system is read through the
//!          contingent system's journal
//! ```
//!
//! Every clause reads the store the supplier was *configured with* rather than
//! the one a handle happens to answer with, because an implementation that
//! reaches the right process and the wrong store is the failure these exist to
//! catch: a `spawn_aggregate` that built an event store of its own per call
//! would hand back a working proxy and leave nothing behind.
//!
//! A slot a store does not supply is refused by the compiler rather than here,
//! so the type-level half of this is fixed by the `compile_fail` doctests on the
//! entry points in `src/` — an integration test cannot express a call that must
//! not compile.
//!
//! The persistor clause reads the process identifier as well as the store. One
//! process per system is what the snapshot contract is written for, so a clone
//! handing back a second process over one store would be a second consumer —
//! and that is invisible to a round trip through the store, which both
//! processes would pass.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use nitinol_eventsource::{
    codec::{Codec, Format, MediaType},
    system::{ContingentSystem, EventSourceSystem},
    Aggregate, Decider, Decision, Event, Never, ProjectionContext, ProjectionId, Projector,
    ProjectorProps,
};
use nitinol_persistence::provider::{
    CustomStore, PersistenceProvider, ProjectionOffsetSlot, SnapshotSlot,
};
use nitinol_persistence::store::{
    Album, EventStore, InMemoryEventStore, InMemoryOffsetStore, InMemorySnapshotStore,
    InMemoryStore, Journal, OffsetScope, OffsetStore, SnapshotStore,
};
use nitinol_persistence::{
    AggregateId, EventType, Family, LoadQuery, MaterializedPath, PersistedSnapshot, TypeName,
};
use nitinol_runtime::ProcessSystem;

// Fixtures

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Incremented;

impl Event for Incremented {
    const EVENT_TYPE: EventType = EventType::new(
        Family::new("system.persistence"),
        TypeName::new("Incremented"),
    );

    type Codec = JsonCodec;
}

#[derive(Default)]
struct Counter;

impl Aggregate for Counter {
    type Event = Incremented;
    type Recover = Never;

    fn apply(&mut self, _event: Incremented) {}
}

struct Increment;

impl Decider<Increment> for Counter {
    type Output = ();
    type Rejection = std::convert::Infallible;

    fn decide(&self, _cmd: Increment) -> Decision<Incremented, (), Self::Rejection> {
        Decision::persist(vec![Incremented]).output(())
    }
}

struct CountingProjector {
    count: Arc<AtomicUsize>,
    notify: Arc<Notify>,
}

#[async_trait]
impl Projector<Incremented> for CountingProjector {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        _event: Incremented,
        _ctx: &mut ProjectionContext<'_, ()>,
    ) -> Result<(), Self::Error> {
        self.count.fetch_add(1, Ordering::SeqCst);
        self.notify.notify_one();
        Ok(())
    }
}

// Helpers

/// How long a clause waits for work a process performs on its own loop.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Event types recorded under `key` in `store`, in stored order.
///
/// Reading the stream back out of a store the clause *named itself* is the only
/// way to tell which store a spawn resolved: the proxy looks identical either
/// way.
async fn stream_event_types(store: &dyn EventStore, key: &AggregateId) -> Vec<MaterializedPath> {
    let loaded: Vec<_> = store
        .load(LoadQuery::by_stream(key))
        .await
        .expect("loading a stream of an in-memory store succeeds")
        .try_collect()
        .await
        .expect("collecting a stream of an in-memory store succeeds");
    loaded.into_iter().map(|event| event.event_type).collect()
}

/// The same, through a handle the framework distributes.
///
/// A [`Journal`] delegates `load` as an inherent method rather than
/// implementing [`EventStore`], so a framework handle needs a reader of its own
/// rather than a `&dyn` coercion.
async fn journal_event_types(journal: &Journal, key: &AggregateId) -> Vec<MaterializedPath> {
    let loaded: Vec<_> = journal
        .load(LoadQuery::by_stream(key))
        .await
        .expect("loading a stream of a journal succeeds")
        .try_collect()
        .await
        .expect("collecting a stream of a journal succeeds");
    loaded.into_iter().map(|event| event.event_type).collect()
}

fn a_snapshot(aggregate_id: &AggregateId, sequence: u64) -> PersistedSnapshot {
    PersistedSnapshot {
        aggregate_id: aggregate_id.clone(),
        sequence,
        payload: Bytes::from_static(b"state"),
        created_at: jiff::Timestamp::now(),
        snapshot_type: "fixture.Snapshot"
            .parse()
            .expect("a dotted path of identifiers is a materialized path"),
        content_type: "application/octet-stream".to_owned(),
        revision: 1,
    }
}

/// The sequence `store` holds for `aggregate`, if any.
async fn snapshot_sequence(store: &dyn SnapshotStore, aggregate: &AggregateId) -> Option<u64> {
    store
        .load_latest(aggregate)
        .await
        .expect("loading from the configured snapshot store succeeds")
        .map(|found| found.sequence)
}

/// The same, through the handle a store answers its snapshot slot with.
async fn album_sequence(album: &Album, aggregate: &AggregateId) -> Option<u64> {
    album
        .load_latest(aggregate)
        .await
        .expect("loading from the configured album succeeds")
        .map(|found| found.sequence)
}

async fn wait_for_count(counter: &Arc<AtomicUsize>, notify: &Arc<Notify>, expected: usize) {
    tokio::time::timeout(PROBE_TIMEOUT, async {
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

/// Wait until `store` holds a position for `projection`, then answer it.
async fn wait_for_offset(
    store: &dyn OffsetStore<Tx = ()>,
    projection: &ProjectionId,
    label: &str,
) -> u64 {
    tokio::time::timeout(PROBE_TIMEOUT, async {
        loop {
            if let Some(held) = store
                .load(&OffsetScope::from(projection))
                .await
                .expect("loading an offset of an in-memory store succeeds")
            {
                return held;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{label}: no position was ever recorded"))
}

/// A store supplying the journal alone, over the handle the caller keeps.
///
/// The backend is named as itself and the caller keeps a clone — there is no
/// type parameter for the journal, because what a store answers with is the
/// erased [`Journal`] whatever the backend was.
fn journal_only(events: &InMemoryEventStore) -> CustomStore {
    CustomStore::builder().eventstore(events.clone()).build()
}

// The event-store slot, through every aggregate entry point

/// `spawn_aggregate(id)` — the only form there is — must persist onto the event
/// store the supplier was configured with.
#[tokio::test]
async fn spawn_aggregate_persists_onto_the_suppliers_event_store() {
    // Given
    let ps = ProcessSystem::new().await;
    let events = InMemoryEventStore::default();
    let system = EventSourceSystem::builder(ps)
        .with_persistence(PersistenceProvider::new(journal_only(&events)))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-spawn-aggregate");

    // When
    let proxy = system.spawn_aggregate::<Counter>(id.clone()).await;
    proxy.ask(Increment).await.expect("ask must succeed");

    // Then
    assert_eq!(
        stream_event_types(&events, &id).await,
        vec![Incremented::EVENT_TYPE.to_path()],
        "a spawn resolves the supplier's event store, so that is where the \
         aggregate's events are"
    );
}

/// `aggregate_props(id)` must pre-wire the same slot, so a caller that needs
/// further configuration before spawning does not have to re-supply a store.
#[tokio::test]
async fn aggregate_props_persists_onto_the_suppliers_event_store() {
    // Given
    let ps = ProcessSystem::new().await;
    let events = InMemoryEventStore::default();
    let system = EventSourceSystem::builder(ps)
        .with_persistence(PersistenceProvider::new(journal_only(&events)))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-aggregate-props");

    // When
    let proxy = system.aggregate_props::<Counter>(id.clone()).spawn().await;
    proxy.ask(Increment).await.expect("ask must succeed");

    // Then
    assert_eq!(
        stream_event_types(&events, &id).await,
        vec![Incremented::EVENT_TYPE.to_path()],
        "props taken from the system carry the supplier's event store"
    );
}

/// `aggregate_proxy(id)` builds a reference without awaiting, and must resolve
/// the same slot when it is first dispatched to.
#[tokio::test]
async fn aggregate_proxy_persists_onto_the_suppliers_event_store() {
    // Given
    let ps = ProcessSystem::new().await;
    let events = InMemoryEventStore::default();
    let system = EventSourceSystem::builder(ps)
        .with_persistence(PersistenceProvider::new(journal_only(&events)))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-aggregate-proxy");

    // When
    let proxy = system.aggregate_proxy::<Counter>(id.clone());
    proxy.ask(Increment).await.expect("ask must succeed");

    // Then
    assert_eq!(
        stream_event_types(&events, &id).await,
        vec![Incremented::EVENT_TYPE.to_path()],
        "a reference resolved at dispatch time activates onto the supplier's \
         event store"
    );
}

/// The supplier the system carries is reachable from it, and it is the one the
/// spawns resolve — which is what lets wiring outside this crate (a saga's own
/// journal, an upstream subscription) resolve the same slot rather than keep an
/// `Arc` of its own beside the system.
#[tokio::test]
async fn the_supplier_the_system_carries_is_the_one_its_spawns_resolve() {
    // Given
    let ps = ProcessSystem::new().await;
    let events = InMemoryEventStore::default();
    let system = EventSourceSystem::builder(ps)
        .with_persistence(PersistenceProvider::new(journal_only(&events)))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-accessor");

    // When
    let proxy = system.spawn_aggregate::<Counter>(id.clone()).await;
    proxy.ask(Increment).await.expect("ask must succeed");

    // Then
    let from_the_system: Journal = system.persistence().event_store();
    assert_eq!(
        journal_event_types(&from_the_system, &id).await,
        vec![Incremented::EVENT_TYPE.to_path()],
        "the store the accessor answers with is the store the spawn wrote to"
    );
}

// The snapshot slot

/// The persistor the system hands back must write to the snapshot store the
/// supplier was configured with.
#[tokio::test]
async fn the_systems_snapshot_persistor_writes_to_the_suppliers_snapshot_store() {
    // Given
    let events = InMemoryEventStore::default();
    let snapshots = InMemorySnapshotStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(events.clone())
                .snapshot(snapshots.clone())
                .build(),
        ))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-snapshot");

    // When
    let persistor = system.snapshot_persistor().await;
    persistor
        .save(a_snapshot(&id, 4))
        .await
        .expect("saving through the persistor must succeed");

    // Then
    assert_eq!(
        snapshot_sequence(&snapshots, &id).await,
        Some(4),
        "the persistor the system distributes resolves the supplier's snapshot \
         slot, so the save is in the store the supplier was configured with"
    );
}

/// A system and a clone of it hand back one persistor, without one being built
/// or injected by the caller.
///
/// The process identifier is the clause. A clone that started a persistor of
/// its own would be a second consumer of one snapshot store, and the save below
/// would still read back — so a round trip alone cannot tell the two apart.
#[tokio::test]
async fn a_system_and_its_clone_hand_back_one_snapshot_persistor() {
    // Given
    let store = InMemoryStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(store.clone()))
        .build()
        .await;
    let handle = system.clone();
    let id = AggregateId::new("system-persistence-snapshot-shared");

    // When
    let from_the_original = system.snapshot_persistor().await;
    let from_the_clone = handle.snapshot_persistor().await;

    // Then
    assert_eq!(
        from_the_original.pid(),
        from_the_clone.pid(),
        "a system and its clone distribute the one persistor process the \
         snapshot contract is written for, rather than one process each"
    );

    // And: that process writes to the snapshot slot the supplier supplies
    from_the_clone
        .save(a_snapshot(&id, 5))
        .await
        .expect("saving through the clone's handle must succeed");
    assert_eq!(
        album_sequence(&store.snapshots(), &id).await,
        Some(5),
        "the shared persistor resolves the snapshot slot of the store the \
         system was built on"
    );
    assert_eq!(
        from_the_original
            .load_latest(id)
            .await
            .expect("loading through the original's handle must succeed")
            .map(|found| found.sequence),
        Some(5),
        "and the handle the original answered with reads what was saved through \
         the clone's"
    );
}

/// The persistor the system distributes and the one a second system over the
/// same supplier distributes reach one store: a snapshot saved through either
/// is loaded through the other.
///
/// A second system is the only way there is to reach a second persistor —
/// there is no low-level entry point that starts one — and what must not follow
/// from building one is a second world.
#[tokio::test]
async fn a_persistor_of_a_second_system_reaches_the_same_snapshot_store() {
    // Given
    let events = InMemoryEventStore::default();
    let provider = PersistenceProvider::new(
        CustomStore::builder()
            .eventstore(events.clone())
            .snapshot(InMemorySnapshotStore::default())
            .build(),
    );
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(provider.clone())
        .build()
        .await;
    let id = AggregateId::new("system-persistence-snapshot-both-ways");

    // When: the save goes through the persistor of a second system over the
    // same supplier
    let directly = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(provider.clone())
        .build()
        .await
        .snapshot_persistor()
        .await;
    directly
        .save(a_snapshot(&id, 6))
        .await
        .expect("saving through the second system's persistor must succeed");

    // Then: the load through the system's persistor answers with it
    assert_eq!(
        system
            .snapshot_persistor()
            .await
            .load_latest(id)
            .await
            .expect("loading through the system's persistor must succeed")
            .map(|found| found.sequence),
        Some(6),
        "both systems resolve the supplier's snapshot slot, so neither has a \
         store of its own"
    );
}

// The projection-offset slot

/// The projector the system wires must follow the supplier's event store and
/// record its position in the supplier's projection slot.
#[tokio::test]
async fn the_systems_projector_follows_the_suppliers_event_store_and_projection_slot() {
    // Given: a system over a store supplying events and projection offsets,
    // with an aggregate that has already decided twice
    let events = InMemoryEventStore::default();
    let projection_offsets = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(events.clone())
                .projection_offsets(projection_offsets.clone())
                .build(),
        ))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-projection");
    let projection = ProjectionId::new("system-persistence-projection-read-model");

    let aggregate = system.spawn_aggregate::<Counter>(id.clone()).await;
    aggregate.ask(Increment).await.expect("ask must succeed");
    aggregate.ask(Increment).await.expect("ask must succeed");

    let count = Arc::new(AtomicUsize::new(0));
    let notify = Arc::new(Notify::new());
    let count_for_producer = Arc::clone(&count);
    let notify_for_producer = Arc::clone(&notify);

    // When
    let _projector = system
        .projector_props(projection.clone(), move || CountingProjector {
            count: Arc::clone(&count_for_producer),
            notify: Arc::clone(&notify_for_producer),
        })
        .with_event::<Incremented>()
        .catchup_from_aggregate(id)
        .spawn()
        .await;

    // Then: it read the supplier's event store
    wait_for_count(&count, &notify, 2).await;
    assert_eq!(
        count.load(Ordering::SeqCst),
        2,
        "the projector catches up over the supplier's event store, so it sees \
         both events the aggregate persisted there"
    );

    // And: it recorded into the supplier's projection slot
    let held = wait_for_offset(
        &projection_offsets,
        &projection,
        "the projector must record into the supplier's projection slot",
    )
    .await;
    assert!(
        held >= 2,
        "the position recorded in the supplier's projection slot must have \
         reached the second event, and is {held}"
    );
}

/// `ProjectorProps::new` names no store, and the system it is spawned on
/// resolves both slots, so a projector built without going through the system's
/// own entry point reaches the same two stores.
#[tokio::test]
async fn projector_props_resolves_both_slots_from_the_system_it_is_spawned_on() {
    // Given
    let store = InMemoryStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(store.clone()))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-projector-props");
    let projection = ProjectionId::new("system-persistence-projector-props-read-model");

    let aggregate = system.spawn_aggregate::<Counter>(id.clone()).await;
    aggregate.ask(Increment).await.expect("ask must succeed");

    let count = Arc::new(AtomicUsize::new(0));
    let notify = Arc::new(Notify::new());
    let count_for_producer = Arc::clone(&count);
    let notify_for_producer = Arc::clone(&notify);

    // When
    let _projector = ProjectorProps::new(projection.clone(), move || CountingProjector {
        count: Arc::clone(&count_for_producer),
        notify: Arc::clone(&notify_for_producer),
    })
    .with_event::<Incremented>()
    .catchup_from_aggregate(id)
    .spawn(&system)
    .await;

    // Then
    wait_for_count(&count, &notify, 1).await;
    let held = wait_for_offset(
        &store.projection_offsets(),
        &projection,
        "props spawned on the system must record into its supplier's projection slot",
    )
    .await;
    assert!(
        held >= 1,
        "the position recorded in the supplier's projection slot must have \
         reached the event, and is {held}"
    );
}

// The contingent system

/// The contingent system keeps the journal the system was built on.
///
/// A saga's dispatch mapping names `ContingentSystem` when the mapping is
/// written, long before a deployment assembles a store, so it has to reach the
/// records that store holds rather than a region built when it was taken. A
/// contingent system that boxed a journal of its own would hand back a working
/// handle onto an empty one, and the mapping holding it would read nothing
/// while the aggregates carried on writing.
#[tokio::test]
async fn the_contingent_system_reaches_the_journal_the_system_was_built_on() {
    // Given
    let store = InMemoryStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(store.clone()))
        .build()
        .await;
    let id = AggregateId::new("system-persistence-contingent");

    // When: the aggregate is spawned on the original system, and the system is
    // turned into a contingent system
    let proxy = system.spawn_aggregate::<Counter>(id.clone()).await;
    proxy.ask(Increment).await.expect("ask must succeed");
    let contingent: ContingentSystem = system.to_contingent();

    // Then: the contingent system's journal is the store's
    assert_eq!(
        journal_event_types(&contingent.event_store(), &id).await,
        vec![Incremented::EVENT_TYPE.to_path()],
        "the contingent system reaches the journal the system it was taken from \
         was built on, so wiring that holds one reads what the aggregates wrote"
    );
}
