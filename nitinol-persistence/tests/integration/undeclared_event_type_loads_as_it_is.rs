//! A row of a type this binary does not declare is loaded as it is.
//!
//! ```gherkin
//!   Scenario: an untyped load over a row nobody declared
//!     Given rows of `Declared` and a row of `Stranger`, a type with an
//!          `impl Event` and no registry entry
//!     When the rows are loaded untyped
//!     Then every row comes back, the stranger's carrying its own path and
//!          payload, at the position it was appended at
//!
//!   Scenario: a typed read of another type
//!     When `Declared` is read
//!     Then the stranger's row is left out and the `Declared` rows are read
//! ```
//!
//! `Stranger`'s family is `Declared`'s whole path, so the prefix a read of
//! `Declared` hands the store reaches the stranger's row: what leaves it out
//! is the read matching each row's path against `Declared`, not the store.

use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt};
use jiff::Timestamp;
use nitinol_contract::{Codec, Event, Format, MediaType};
use nitinol_persistence::store::{EventStore, InMemoryEventStore, TypedLoad};
use nitinol_persistence::{
    linked_registry, AppendingEvent, DeclarationKind, EventType, Family, LoadQuery, LoadedEvent,
    TypeName,
};

const DECLARED: EventType =
    EventType::new(Family::new("undeclared.load"), TypeName::new("Declared"));
/// Within `DECLARED`'s path, so a prefix naming `DECLARED` reaches its rows.
const STRANGER: EventType = EventType::new(
    Family::new("undeclared.load.Declared"),
    TypeName::new("Stranger"),
);

#[derive(Debug, Clone, PartialEq)]
struct Declared(String);

impl Event for Declared {
    const EVENT_TYPE: EventType = DECLARED;

    type Codec = Utf8;
}

/// Declared by hand, with no entry placed in `EVENT_REGISTRY`.
#[derive(Debug, Clone, PartialEq)]
struct Stranger(String);

impl Event for Stranger {
    const EVENT_TYPE: EventType = STRANGER;

    type Codec = Utf8;
}

/// A payload is its text.
struct Utf8;

impl Format for Utf8 {
    const CONTENT_TYPE: MediaType = MediaType::new("text/plain");
}

impl Codec<Declared> for Utf8 {
    type Error = std::str::Utf8Error;

    fn encode(value: &Declared) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.clone()))
    }

    fn decode(payload: &[u8]) -> Result<Declared, Self::Error> {
        Ok(Declared(std::str::from_utf8(payload)?.to_owned()))
    }
}

impl Codec<Stranger> for Utf8 {
    type Error = std::str::Utf8Error;

    fn encode(value: &Stranger) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.clone()))
    }

    fn decode(payload: &[u8]) -> Result<Stranger, Self::Error> {
        Ok(Stranger(std::str::from_utf8(payload)?.to_owned()))
    }
}

const STREAM: &str = "undeclared-stream";

fn instant(nth: u64) -> Timestamp {
    let offset = i64::try_from(nth).expect("a fixture index fits in i64");
    Timestamp::from_second(1_700_000_000 + offset)
        .expect("a second count inside the supported range is a timestamp")
}

fn row<E: Event>(sequence: u64, payload: &'static str) -> AppendingEvent {
    AppendingEvent {
        sequence,
        event_type: E::EVENT_TYPE,
        payload: Bytes::from_static(payload.as_bytes()),
        occurred_at: instant(sequence),
    }
}

/// `Declared`, then `Stranger`, then `Declared`, in one stream.
async fn seeded() -> InMemoryEventStore {
    let store = InMemoryEventStore::default();
    store
        .append(
            STREAM,
            vec![
                row::<Declared>(1, "first"),
                row::<Stranger>(2, "nobody declared me"),
                row::<Declared>(3, "second"),
            ],
        )
        .await
        .expect("appending a fixture row succeeds");
    store
}

#[test]
fn the_stranger_is_declared_by_no_linked_entry() {
    let registry = linked_registry()
        .expect("a binary whose entries claim distinct canonical paths builds its registry");

    assert!(
        registry
            .lookup(DeclarationKind::Event, &STRANGER.to_path())
            .is_none(),
        "the fixture needs a type this binary does not declare, or the pass-through is not \
         exercised"
    );
}

#[tokio::test]
async fn an_untyped_load_serves_a_row_nobody_declared_with_its_path() {
    let store = seeded().await;

    let loaded: Vec<LoadedEvent> = store
        .load(LoadQuery::default())
        .await
        .expect("loading from the reference implementation is served")
        .try_collect()
        .await
        .expect("a row of an undeclared type is not a load error");

    let served: Vec<(u64, String, Bytes)> = loaded
        .into_iter()
        .map(|row| (row.sequence, row.event_type.to_string(), row.payload))
        .collect();
    assert_eq!(
        served,
        vec![
            (
                1,
                "undeclared.load.Declared".to_owned(),
                Bytes::from_static(b"first")
            ),
            (
                2,
                "undeclared.load.Declared.Stranger".to_owned(),
                Bytes::from_static(b"nobody declared me")
            ),
            (
                3,
                "undeclared.load.Declared".to_owned(),
                Bytes::from_static(b"second")
            ),
        ],
        "every row comes back in its place, the undeclared one carrying the path and payload it \
         was appended with"
    );
}

#[tokio::test]
async fn the_path_a_loaded_row_carries_is_the_appended_types_path() {
    let store = seeded().await;

    let loaded: Vec<LoadedEvent> = store
        .load(LoadQuery::by_event_type(STRANGER))
        .await
        .expect("loading from the reference implementation is served")
        .try_collect()
        .await
        .expect("a row of an undeclared type is not a load error");

    let [stranger] = loaded.as_slice() else {
        panic!("one stranger row was appended, and the load served {loaded:?}")
    };
    assert_eq!(
        stranger.event_type,
        STRANGER.to_path(),
        "the row carries the owned path of the type it was appended as"
    );
    assert!(
        stranger.event_type.matches::<Stranger>() && !stranger.event_type.matches::<Declared>(),
        "the path matches the type that wrote it and no other"
    );
}

#[tokio::test]
async fn a_typed_read_of_another_type_leaves_the_undeclared_row_out() {
    assert!(
        STRANGER.to_path().is_within(&DECLARED.to_path()),
        "the fixture needs the stranger's rows within the prefix a read of `Declared` hands the \
         store, or it is the store rather than the read that leaves them out"
    );
    let store = seeded().await;

    let read: Vec<(u64, Declared)> = store
        .read(LoadQuery::of::<Declared>())
        .await
        .expect("a typed read over the reference implementation is served")
        .map(|item| {
            let typed = item.expect("every `Declared` row is readable");
            (typed.sequence, typed.event)
        })
        .collect()
        .await;

    assert_eq!(
        read,
        vec![
            (1, Declared("first".to_owned())),
            (3, Declared("second".to_owned())),
        ],
        "a read of `Declared` keeps the rows whose path matches `Declared` and skips the \
         undeclared row, rather than decoding it as `Declared` or failing on it"
    );
}
