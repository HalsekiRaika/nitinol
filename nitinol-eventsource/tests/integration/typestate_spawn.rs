use async_trait::async_trait;
use bytes::Bytes;

use nitinol_eventsource::system::EventSourceSystem;
use nitinol_eventsource::{
    codec::{Codec, Format, MediaType},
    Aggregate, AggregateProps, Decider, Decision, Event, Never, ProjectionContext, ProjectionId,
    Projector, ProjectorProps,
};
use nitinol_persistence::provider::{CustomStore, PersistenceProvider};
use nitinol_persistence::store::{InMemoryEventStore, InMemoryOffsetStore, Journal};
use nitinol_persistence::{AggregateId, EventType, Family, TypeName};
use nitinol_runtime::ProcessSystem;

// Fixtures: minimal aggregate

#[derive(Default)]
struct Counter;

#[derive(Clone, PartialEq, Debug)]
struct Incremented;

impl Event for Incremented {
    const EVENT_TYPE: EventType = EventType::new(Family::new(""), TypeName::new("Incremented"));

    type Codec = IncrementedCodec;
}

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

// Fixtures: minimal codec

struct IncrementedCodec;

impl Format for IncrementedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Incremented> for IncrementedCodec {
    type Error = std::convert::Infallible;

    fn encode(_: &Incremented) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_: &[u8]) -> Result<Incremented, Self::Error> {
        Ok(Incremented)
    }
}

// Fixtures: minimal projector

struct NoopProjector;

#[async_trait]
impl Projector<Incremented> for NoopProjector {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        _event: Incremented,
        _ctx: &mut ProjectionContext<'_, ()>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
}

// Positive path: AggregateProps::new().spawn()

/// The correct AggregateProps builder chain must compile and run successfully.
///
/// There is no codec step: `Incremented` names the codec that writes it, so
/// `new` is followed straight by `spawn`.
#[tokio::test]
async fn aggregate_props_correct_chain_compiles_and_spawns() {
    // Given
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(Journal::from(
            InMemoryEventStore::default(),
        )))
        .build()
        .await;

    // When: the full required chain
    let proxy = AggregateProps::<Counter>::new(AggregateId::new("typestate-agg-ok"))
        .spawn(&system)
        .await;

    // Then: spawn succeeds — proxy is usable
    proxy
        .ask(Increment)
        .await
        .expect("ask must succeed after correct typestate chain");
}

// Positive path: ProjectorProps full mandatory chain

/// The correct ProjectorProps builder chain must compile and run successfully.
#[tokio::test]
async fn projector_props_correct_chain_compiles_and_spawns() {
    // Given
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(InMemoryEventStore::default())
                .projection_offsets(offset_store)
                .build(),
        ))
        .build()
        .await;

    // When: full required chain
    let _proxy = ProjectorProps::new(ProjectionId::new("typestate-proj-ok"), NoopProjector::new)
        .with_event::<Incremented>() // EventUnset → EventSet
        .catchup_from_global() // OriginUnset → OriginSet
        .spawn(&system) // only EventSet + OriginSet
        .await;

    // Then: spawn succeeds (no panic, no compile error)
}

impl NoopProjector {
    fn new() -> Self {
        NoopProjector
    }
}

// Positive path: multiple with_event() calls are allowed

/// Calling with_event() more than once must remain valid.
/// Registering multiple event types (EventSet → EventSet) must not be blocked.
#[tokio::test]
async fn projector_props_multiple_with_event_calls_compile_and_spawn() {
    // Given
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(InMemoryEventStore::default())
                .projection_offsets(offset_store)
                .build(),
        ))
        .build()
        .await;

    // When: two with_event() calls followed by catchup → spawn
    let _proxy = ProjectorProps::new(
        ProjectionId::new("typestate-multi-event-ok"),
        NoopProjector::new,
    )
    .with_event::<Incremented>() // first event type
    .with_event::<Incremented>() // second call: EventSet → EventSet
    .catchup_from_global()
    .spawn(&system)
    .await;

    // Then: spawn succeeds with multiple event registrations
}

// Positive path: catchup_from_aggregate variant

/// catchup_from_aggregate() must transition OriginUnset → OriginSet, enabling spawn().
#[tokio::test]
async fn projector_props_catchup_from_aggregate_enables_spawn() {
    // Given
    let offset_store = InMemoryOffsetStore::default();
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(InMemoryEventStore::default())
                .projection_offsets(offset_store)
                .build(),
        ))
        .build()
        .await;

    let agg_id = AggregateId::new("typestate-agg-origin");

    // When: using catchup_from_aggregate instead of catchup_from_global
    let _proxy = ProjectorProps::new(
        ProjectionId::new("typestate-proj-agg-origin"),
        NoopProjector::new,
    )
    .with_event::<Incremented>()
    .catchup_from_aggregate(agg_id) // OriginUnset → OriginSet
    .spawn(&system)
    .await;

    // Then: spawn succeeds
}

// Compile-fail coverage
//
// The following scenarios must produce COMPILE ERRORS and are verified via
// rustdoc compile_fail doctests embedded in the AggregateProps::spawn and
// ProjectorProps::spawn rustdoc comments.
// See: nitinol-eventsource/src/process/props.rs and
//      nitinol-eventsource/src/projection/props.rs
