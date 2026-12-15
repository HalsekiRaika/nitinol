//! Acceptance scenario "a contract layer that does not depend on tokio / use
//! in a tokio-free configuration":
//! with `nitinol = { features = ["contract"] }` alone, `#[derive(Event)]`,
//! `Aggregate`, `Snapshotable`, `Decider` and `Query` must be usable and
//! behave as specified.
//!
//! Everything here is reached through `nitinol::contract` only — the event
//! identity types included, since they are part of the contract a domain
//! writes against. Referring to `nitinol::eventsource` or
//! `nitinol::runtime` would make the file compile only in a Tokio-bearing
//! configuration and would silently void the scenario.
//!
//! Run with: `cargo test -p nitinol --no-default-features --features contract`.
#![cfg(feature = "contract")]

use bytes::Bytes;
use nitinol::contract::{
    Accepting, Aggregate, Codec, Decider, Decision, Event, EventType, Format, Latest, MediaType,
    Query, Snapshot, Snapshotable,
};

#[derive(Clone, Event)]
#[event(family = "shop.orders", codec = PlacedCodec)]
struct Placed;

struct PlacedCodec;

impl Format for PlacedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Placed> for PlacedCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Placed) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Placed, Self::Error> {
        Ok(Placed)
    }
}

#[derive(Clone, Event)]
#[event(family = "shop.counter", codec = CounterEventCodec)]
enum CounterEvent {
    Incremented,
    Decremented,
}

struct CounterEventCodec;

impl Format for CounterEventCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<CounterEvent> for CounterEventCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &CounterEvent) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<CounterEvent, Self::Error> {
        Ok(CounterEvent::Incremented)
    }
}

/// The snapshot value is its own type, and names its own format through
/// `Snapshot::Codec`.
#[derive(Snapshot)]
#[snapshot(family = "shop.counter.snapshot", codec = CounterSnapshotCodec)]
struct CounterSnapshot(i64);

struct CounterSnapshotCodec;

impl Format for CounterSnapshotCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<CounterSnapshot> for CounterSnapshotCodec {
    type Error = std::convert::Infallible;

    fn encode(value: &CounterSnapshot) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(payload: &[u8]) -> Result<CounterSnapshot, Self::Error> {
        let mut buf = [0u8; 8];
        let taken = payload.len().min(8);
        buf[..taken].copy_from_slice(&payload[..taken]);
        Ok(CounterSnapshot(i64::from_be_bytes(buf)))
    }
}

#[derive(Default)]
struct Counter {
    value: i64,
}

impl Aggregate for Counter {
    type Event = CounterEvent;
    type Recover = Latest;

    fn apply(&mut self, event: CounterEvent) {
        match event {
            CounterEvent::Incremented => self.value += 1,
            CounterEvent::Decremented => self.value -= 1,
        }
    }
}

impl Snapshotable for Counter {
    type Snapshot = CounterSnapshot;

    fn capture(&self) -> CounterSnapshot {
        CounterSnapshot(self.value)
    }

    fn recover(snapshot: CounterSnapshot) -> Self {
        Counter { value: snapshot.0 }
    }
}

struct Increment;
struct AtCeiling;

impl Decider<Increment> for Counter {
    type Output = i64;
    type Rejection = AtCeiling;

    fn decide(&self, _: Increment) -> Decision<CounterEvent, i64, AtCeiling> {
        // Named explicitly (rather than chained) to prove `Accepting` itself
        // resolves through `nitinol::contract`, not just `Decider`/`Decision`.
        let accepting: Accepting<CounterEvent, i64, AtCeiling> =
            Decision::persist(vec![CounterEvent::Incremented]);
        accepting.output(self.value + 1)
    }
}

struct CurrentValue;

impl Query<CurrentValue> for Counter {
    type Response = i64;
    type Error = std::convert::Infallible;

    fn query(&self, _: CurrentValue) -> Result<i64, std::convert::Infallible> {
        Ok(self.value)
    }
}

/// Given a struct deriving `Event` in a `contract`-only build, When its
/// `EVENT_TYPE` is read, Then the derive resolved the trait through the
/// contract path and wrote the identity the attribute named.
#[test]
fn derived_struct_event_is_usable_through_the_contract_facade() {
    assert_eq!(Placed::EVENT_TYPE, EventType::new("shop.orders.Placed"),);
}

/// Given an enum deriving `Event` in a `contract`-only build, When its
/// `EVENT_TYPE` is read, Then it is the identity named after the enum — proving
/// the generated `::nitinol::contract::{EventType, Family, TypeName}`
/// references resolve without the `eventsource` feature.
#[test]
fn derived_enum_event_is_usable_through_the_contract_facade() {
    assert_eq!(
        CounterEvent::EVENT_TYPE,
        EventType::new("shop.counter.CounterEvent"),
    );
    assert_eq!(
        CounterEvent::EVENT_TYPE.to_path().to_string(),
        "shop.counter.CounterEvent",
        "every arm of the enum is written down under this one path"
    );
}

/// Given an aggregate implemented against `nitinol::contract::Aggregate`, When
/// events are applied, Then state advances synchronously — no async runtime is
/// constructed anywhere in this test, which is the reason the contract crate
/// exists.
#[test]
fn aggregate_applies_events_without_an_async_runtime() {
    let mut counter = Counter::default();

    counter.apply(CounterEvent::Incremented);
    counter.apply(CounterEvent::Incremented);
    counter.apply(CounterEvent::Decremented);

    assert_eq!(counter.value, 1);
}

/// Given a `Snapshotable` aggregate, When a snapshot is captured and restored,
/// Then the restored aggregate resumes from the captured state and keeps
/// applying events from there.
#[test]
fn snapshot_capture_and_restore_round_trips() {
    let mut counter = Counter::default();
    counter.apply(CounterEvent::Incremented);
    counter.apply(CounterEvent::Incremented);

    let snapshot = counter.capture();
    assert_eq!(snapshot.0, 2);

    let mut restored = Counter::recover(snapshot);
    assert_eq!(restored.value, 2);

    restored.apply(CounterEvent::Decremented);
    assert_eq!(restored.value, 1);
}

/// Given a `Decider` and a `Query` implemented against `nitinol::contract`,
/// When a command is decided and the state is queried, Then both resolve and
/// answer synchronously — proving `Decider`, `Decision`, `Accepting` and
/// `Query` are reachable through the `contract` facade, not just through
/// `nitinol::eventsource`.
#[test]
fn decider_and_query_are_usable_through_the_contract_facade() {
    let counter = Counter::default();

    let decision = counter.decide(Increment);
    assert!(matches!(decision, Decision::Accept { output: 1, .. }));

    assert_eq!(counter.query(CurrentValue), Ok(0));
}

/// Given a `contract`-only build, When the rest of the identity contract is
/// named through the facade, Then it is there: the owned path and the family
/// and type name its view divides into, the parse refusal, the entry a
/// declaration tells the machinery its path with, and the reserved-namespace
/// rule.
#[test]
fn the_identity_contract_is_reachable_through_the_contract_facade() {
    use nitinol::contract::{
        is_within_reserved_namespace, EventRegistryEntry, EventTypeParseError, Family,
        MaterializedPath, TypeName, RESERVED_NAMESPACE,
    };

    const DECLARED: &EventType = EventType::new("shop.orders.Placed");
    const OCTETS: MediaType = MediaType::new("application/octet-stream");
    let entry = EventRegistryEntry::event("contract_feature::Placed", DECLARED, 1, OCTETS);
    assert_eq!(entry.path(), DECLARED);

    let path: MaterializedPath = Placed::EVENT_TYPE.to_owned();
    assert_eq!(path, Placed::EVENT_TYPE);
    let family: &Family = path.family();
    let type_name: &TypeName = path.type_name();
    assert_eq!(
        (family.as_str(), type_name.as_str()),
        ("shop.orders", "Placed")
    );

    assert!(matches!(
        "".parse::<MaterializedPath>(),
        Err(EventTypeParseError::Empty)
    ));

    assert!(is_within_reserved_namespace(RESERVED_NAMESPACE));
}
