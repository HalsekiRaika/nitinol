//! `Shutdown` reaches the event-source systems.
//!
//! ```gherkin
//!   Scenario: an event-source system shuts down its process system
//!     Given an event-source system with one aggregate running
//!     When it is shut down
//!     Then its process system is Stopped
//!
//!   Scenario: a contingent system shuts down its process system
//!     Given a contingent system with one aggregate running through it
//!     When it is shut down
//!     Then its process system is Stopped
//! ```
//!
//! `Shutdown` is imported from this crate, not from `nitinol-runtime`, and is
//! called on the event-source system itself: that is the re-export and the
//! two impls a caller without a direct runtime dependency relies on.

use std::time::Duration;

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use nitinol_eventsource::system::{ContingentSystem, EventSourceSystem};
use nitinol_eventsource::Shutdown;
use nitinol_eventsource::{
    codec::{Codec, Format, MediaType},
    Aggregate, Decider, Decision, Event, Never,
};
use nitinol_persistence::provider::PersistenceProvider;
use nitinol_persistence::store::InMemoryStore;
use nitinol_persistence::{AggregateId, EventType, Family, TypeName};
use nitinol_runtime::{ProcessSystem, SystemState};

/// How long a shutdown may take before the test fails instead of hanging.
const LIMIT: Duration = Duration::from_secs(5);

// Fixtures

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Incremented;

impl Event for Incremented {
    const EVENT_TYPE: EventType =
        EventType::new(Family::new("shutdown"), TypeName::new("Incremented"));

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

async fn counter_system() -> EventSourceSystem<InMemoryStore> {
    let ps = ProcessSystem::new().await;
    EventSourceSystem::builder(ps)
        .with_persistence(PersistenceProvider::new(InMemoryStore::default()))
        .build()
        .await
}

#[tokio::test]
async fn shutting_down_an_event_source_system_stops_its_process_system() {
    // Given: an event-source system with one aggregate running
    let system = counter_system().await;
    system
        .spawn_aggregate::<Counter>(AggregateId::new("shutdown-typed"))
        .await
        .ask(Increment)
        .await
        .expect("the aggregate is running and persists the command");

    // When: it is shut down
    tokio::time::timeout(LIMIT, system.shutdown())
        .await
        .expect("the event-source system's shutdown returns");

    // Then: its process system is Stopped
    assert_eq!(system.process_system().state(), SystemState::Stopped);
}

#[tokio::test]
async fn shutting_down_a_contingent_system_stops_its_process_system() {
    // Given: a contingent system with one aggregate running through it
    let contingent: ContingentSystem = counter_system().await.to_contingent();
    contingent
        .spawn_aggregate::<Counter>(AggregateId::new("shutdown-contingent"))
        .await
        .ask(Increment)
        .await
        .expect("the aggregate is running and persists the command");

    // When: it is shut down
    tokio::time::timeout(LIMIT, contingent.shutdown())
        .await
        .expect("the contingent system's shutdown returns");

    // Then: its process system is Stopped
    assert_eq!(contingent.process_system().state(), SystemState::Stopped);
}
