//! What a column has to give back unchanged: the instant an event occurred at,
//! the path of the type it carries, and the content type and revision it states.
//!
//! ```gherkin
//!   Scenario: occurred_at survives the column
//!     Given events carrying instants of the caller's choosing
//!     When they are read back
//!     Then each one carries the instant it was appended with, held at the
//!          resolution the column has — never the moment the row was written
//!
//!   Scenario: a round-trip with nothing registered
//!     Given events of every shape an event type has, declared nowhere
//!     When a store opened with `PostgresEventStore::new(pool)` appends and
//!          loads them
//!     Then each one carries the path of the event type it was stored from
//!
//!   Scenario: a row of a type no declaration claims
//!     Given a row written into the journal by hand, carrying a path nothing
//!          in this binary declares
//!     When the stream is loaded
//!     Then the row is served with the path it carried
//!     And a typed read of another type leaves it out
//!
//!   Scenario: the envelope survives the columns
//!     Given rows appended with different content types and revisions
//!     When they are read back
//!     Then each one carries the content type and revision it was appended with
//!
//!   Scenario: a row whose type column is not a path
//!     Given rows carrying `a..b` and the empty string, between rows that are
//!          well formed
//!     When the stream is loaded
//!     Then each malformed row fails its own load with `MalformedEventType`,
//!          naming the string it carried, and the rows around it are served
//! ```
//!
//! The store parses the column into a path where the row crosses into the
//! process and asks no registry what the path names: knowing a type is the
//! work of a typed read, not of the store. Rows written by hand reach the
//! journal past every append, which is how a row of a type this binary does not
//! declare — or a column no append could have written — is put in front of a
//! load.
//!
//! Running any of this needs a database. Where none can be reached the clause
//! judges nothing, which is not evidence that it holds.

use super::fixture;
use super::harness;

use bytes::Bytes;
use fixture::{at, committed, observe, typed, OCCURRED_AT_MICROSECOND};
use futures_util::StreamExt;
use jiff::Timestamp;
use nitinol_eventsource::codec::{Codec, Format, MediaType};
use nitinol_eventsource::Event;
use nitinol_persistence::error::LoadError;
use nitinol_persistence::store::{Journal, TypedLoad};
use nitinol_persistence::{
    AppendingEvent, EventType, Family, LoadQuery, LoadedEvent, MaterializedPath,
    MaterializedPathParseError, TypeName,
};
use nitinol_sqlx::{MalformedEventType, PostgresEventStore};
use sqlx::PgPool;

const BARE: EventType = EventType::new(Family::new(""), TypeName::new("Bare"));
const NESTED: EventType =
    EventType::new(Family::new("sqlx.round-trip.deep"), TypeName::new("Nested"));
const CHOICE: EventType = EventType::new(Family::new("sqlx.round-trip"), TypeName::new("Choice"));

/// The type a typed read in this file reads.
const KNOWN: EventType = EventType::new(Family::new("sqlx.round-trip"), TypeName::new("Known"));

/// A path no declaration in this binary claims, within `KNOWN`'s path so that
/// the prefix a read of `KNOWN` hands the store reaches it: what leaves it out
/// of the read is the read matching each row against `KNOWN`, not the store.
const UNDECLARED_PATH: &str = "sqlx.round-trip.Known.Undeclared";

#[derive(Debug, Clone, PartialEq)]
struct Known(String);

impl Event for Known {
    const EVENT_TYPE: EventType = KNOWN;

    type Codec = Utf8;
}

/// A payload is its text.
struct Utf8;

impl Format for Utf8 {
    const CONTENT_TYPE: MediaType = MediaType::new("text/plain");
}

impl Codec<Known> for Utf8 {
    type Error = std::str::Utf8Error;

    fn encode(value: &Known) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.clone()))
    }

    fn decode(payload: &[u8]) -> Result<Known, Self::Error> {
        Ok(Known(std::str::from_utf8(payload)?.to_owned()))
    }
}

/// Writes one row into the journal past the store, with the type column
/// holding exactly `event_type`.
///
/// Every row states the content type and revision `Known` declares, whatever
/// its path: a typed read that kept a row of another path would then read it
/// as one more `Known` value rather than refuse it.
///
/// The schema is fresh, so a clause numbers the global positions itself from
/// one; nothing appends through the store afterwards.
async fn written_by_hand(
    pool: &PgPool,
    stream: &str,
    sequence: i64,
    event_type: &str,
    payload: &[u8],
) {
    sqlx::query(
        r#"
        INSERT INTO nitinol_journal
            (persistence_id, sequence_number, global_sequence, event_type, payload, occurred_at,
             content_type, revision)
        VALUES ($1, $2, $2, $3, $4, '2023-11-14 22:13:20+00'::timestamptz, $5, $6)
        "#,
    )
    .bind(stream)
    .bind(sequence)
    .bind(event_type)
    .bind(payload)
    .bind(Utf8::CONTENT_TYPE.as_str())
    .bind(i32::try_from(Known::REVISION).expect("a fixture revision fits in INTEGER"))
    .execute(pool)
    .await
    .expect("the schema this clause was handed must take a row written by hand");
}

fn journal_over(pool: PgPool) -> Journal {
    Journal::from(
        PostgresEventStore::new(pool)
            .expect("the event types this test binary linked claim distinct canonical paths"),
    )
}

fn path(text: &str) -> MaterializedPath {
    text.parse()
        .expect("a fixture path parses as a materialized path")
}

#[tokio::test]
async fn occurred_at_round_trips_at_the_microsecond_resolution_the_column_holds() {
    const STREAM: &str = "sqlx.round-trip.occurred-at";

    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let store = backend.bring_up_store().await;

    let aligned = microseconds(OCCURRED_AT_MICROSECOND);
    let sub_microsecond = nanoseconds(i128::from(OCCURRED_AT_MICROSECOND) * 1_000 + 789);
    let before_epoch = nanoseconds(-1_234_567_891);

    committed(
        &store,
        STREAM,
        vec![
            at(1, b"aligned", aligned),
            at(2, b"sub-microsecond", sub_microsecond),
            at(3, b"before-epoch", before_epoch),
        ],
    )
    .await;

    let served = observe(&store, LoadQuery::by_stream(STREAM)).await;

    let round_tripped: Vec<Timestamp> = served.iter().map(|event| event.occurred_at).collect();
    assert_eq!(
        round_tripped,
        vec![
            aligned,
            microseconds(OCCURRED_AT_MICROSECOND),
            microseconds(-1_234_567),
        ],
        "occurred_at is the caller's instant at the column's microsecond resolution, a finer \
         component truncated towards zero — never the moment the row was written"
    );
}

#[tokio::test]
async fn every_shape_of_event_type_round_trips_with_nothing_registered() {
    const STREAM: &str = "sqlx.round-trip.event-type";

    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let store = backend.bring_up_store().await;
    committed(
        &store,
        STREAM,
        vec![
            typed(1, BARE, b"bare"),
            typed(2, NESTED, b"nested"),
            typed(3, CHOICE, b"choice"),
        ],
    )
    .await;

    let served = observe(&store, LoadQuery::by_stream(STREAM)).await;

    let round_tripped: Vec<MaterializedPath> =
        served.into_iter().map(|event| event.event_type).collect();
    assert_eq!(
        round_tripped,
        vec![BARE.to_path(), NESTED.to_path(), CHOICE.to_path()],
        "a store opened over a pool alone serves every row with the path its type is written \
         down as — an empty family and a deep one included — and none of these types is \
         declared anywhere in this binary"
    );
}

#[tokio::test]
async fn a_row_of_a_type_no_declaration_claims_is_loaded_with_its_path() {
    const STREAM: &str = "sqlx.round-trip.undeclared";

    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let schema = backend.migrated_schema().await;
    let pool = schema.pool();
    written_by_hand(&pool, STREAM, 1, "sqlx.round-trip.Known", b"first").await;
    written_by_hand(&pool, STREAM, 2, UNDECLARED_PATH, b"nobody declared me").await;
    written_by_hand(&pool, STREAM, 3, "sqlx.round-trip.Known", b"second").await;
    let store = journal_over(pool);

    let served: Vec<(u64, MaterializedPath, Bytes)> = observe(&store, LoadQuery::by_stream(STREAM))
        .await
        .into_iter()
        .map(|event| (event.sequence, event.event_type, event.payload))
        .collect();

    assert_eq!(
        served,
        vec![
            (1, KNOWN.to_path(), Bytes::from_static(b"first")),
            (
                2,
                path(UNDECLARED_PATH),
                Bytes::from_static(b"nobody declared me")
            ),
            (3, KNOWN.to_path(), Bytes::from_static(b"second")),
        ],
        "a row whose path nothing in this binary declares is served as it is, carrying the path \
         it was stored with, rather than failing its load"
    );
}

#[tokio::test]
async fn a_typed_read_of_another_type_leaves_a_row_no_declaration_claims_out() {
    const STREAM: &str = "sqlx.round-trip.undeclared.typed";

    assert!(
        path(UNDECLARED_PATH).is_within(&KNOWN.to_path()),
        "the fixture needs the undeclared row within the prefix a read of `Known` hands the \
         store, or it is the store rather than the read that leaves it out"
    );
    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let schema = backend.migrated_schema().await;
    let pool = schema.pool();
    written_by_hand(&pool, STREAM, 1, "sqlx.round-trip.Known", b"first").await;
    written_by_hand(&pool, STREAM, 2, UNDECLARED_PATH, b"nobody declared me").await;
    written_by_hand(&pool, STREAM, 3, "sqlx.round-trip.Known", b"second").await;
    let store = journal_over(pool);

    let read: Vec<(u64, Known)> = store
        .read(LoadQuery::of::<Known>())
        .await
        .unwrap_or_else(|failure| panic!("the store failed a typed read outright: {failure}"))
        .map(|item| {
            let typed = item.unwrap_or_else(|failure| {
                panic!("a typed read of `Known` failed on a row: {failure}")
            });
            (typed.sequence, typed.event)
        })
        .collect()
        .await;

    assert_eq!(
        read,
        vec![
            (1, Known("first".to_owned())),
            (3, Known("second".to_owned())),
        ],
        "a read of `Known` keeps the rows whose path matches `Known` and skips the undeclared \
         row, rather than decoding it as `Known` or failing on it"
    );
}

#[tokio::test]
async fn a_row_whose_type_column_is_not_a_path_fails_its_own_load() {
    const STREAM: &str = "sqlx.round-trip.malformed";

    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let schema = backend.migrated_schema().await;
    let pool = schema.pool();
    written_by_hand(&pool, STREAM, 1, "sqlx.round-trip.Known", b"before").await;
    written_by_hand(&pool, STREAM, 2, "a..b", b"empty segment").await;
    written_by_hand(&pool, STREAM, 3, "sqlx.round-trip.Known", b"between").await;
    written_by_hand(&pool, STREAM, 4, "", b"empty").await;
    written_by_hand(&pool, STREAM, 5, "sqlx.round-trip.Known", b"after").await;
    let store = journal_over(pool);

    let mut rows = store
        .load(LoadQuery::by_stream(STREAM))
        .await
        .expect("a load a store can answer at all opens its stream");

    served_as(rows.next().await, 1, b"before");

    let empty_segment = malformed(rows.next().await, "a..b");
    assert!(
        matches!(
            empty_segment.source,
            MaterializedPathParseError::EmptySegment { index: 1, .. }
        ),
        "`a..b` is refused for its empty second segment, and the failure carried {:?}",
        empty_segment.source
    );

    served_as(rows.next().await, 3, b"between");

    let empty = malformed(rows.next().await, "");
    assert!(
        matches!(empty.source, MaterializedPathParseError::Empty),
        "the empty string is refused as a path with no segment, and the failure carried {:?}",
        empty.source
    );

    served_as(rows.next().await, 5, b"after");
    assert!(
        rows.next().await.is_none(),
        "the stream held five rows, and the store served more than five"
    );
}

/// Requires the next item to be the well-formed `Known` row at `sequence`.
fn served_as(item: Option<Result<LoadedEvent, LoadError>>, sequence: u64, payload: &[u8]) {
    match item {
        Some(Ok(event)) => {
            assert_eq!(
                (event.sequence, event.event_type, event.payload.as_ref()),
                (sequence, KNOWN.to_path(), payload),
                "a malformed row fails its own load and leaves the rows around it served"
            );
        }
        Some(Err(failure)) => panic!(
            "the well-formed row at sequence {sequence} is served, and the store reported \
             {failure}"
        ),
        None => panic!("the stream ended before the well-formed row at sequence {sequence}"),
    }
}

/// Requires the next item to be the load failure of a row carrying `stored`,
/// and hands back what the failure named.
fn malformed(item: Option<Result<LoadedEvent, LoadError>>, stored: &str) -> MalformedEventType {
    match item {
        Some(Err(LoadError::Backend(failure))) => {
            let Ok(malformed) = failure.downcast::<MalformedEventType>() else {
                panic!(
                    "a row whose type column {stored:?} is not a path fails with \
                     `MalformedEventType`, and the store reported something else"
                )
            };
            assert_eq!(
                malformed.path, stored,
                "the failure names the string the row carried, exactly as stored"
            );
            *malformed
        }
        Some(Err(other)) => panic!(
            "a row whose type column {stored:?} is not a path is a backend failure, and the \
             store reported {other}"
        ),
        Some(Ok(event)) => panic!(
            "a row whose type column {stored:?} is not a path cannot be served, and the store \
             served it as {}",
            event.event_type
        ),
        None => panic!("the stream ended before the row carrying {stored:?}"),
    }
}

fn microseconds(count: i64) -> Timestamp {
    Timestamp::from_microsecond(count)
        .expect("a microsecond count inside the supported range is a timestamp")
}

fn nanoseconds(count: i128) -> Timestamp {
    Timestamp::from_nanosecond(count)
        .expect("a nanosecond count inside the supported range is a timestamp")
}

#[tokio::test]
async fn the_content_type_and_revision_each_row_was_appended_with_come_back() {
    const STREAM: &str = "sqlx.round-trip.envelope";

    let Some(backend) = harness::postgres_backend().await else {
        return;
    };
    let store = backend.bring_up_store().await;
    committed(
        &store,
        STREAM,
        vec![
            AppendingEvent::of::<Known>(1, Bytes::from_static(b"known"), Timestamp::UNIX_EPOCH),
            AppendingEvent {
                sequence: 2,
                event_type: BARE,
                content_type: MediaType::new("application/vnd.round-trip.bare+json; charset=utf-8"),
                revision: 7,
                payload: Bytes::from_static(b"bare"),
                occurred_at: Timestamp::UNIX_EPOCH,
            },
        ],
    )
    .await;

    let served: Vec<(u64, String, u32)> = observe(&store, LoadQuery::by_stream(STREAM))
        .await
        .into_iter()
        .map(|event| (event.sequence, event.content_type, event.revision))
        .collect();

    assert_eq!(
        served,
        vec![
            (1, "text/plain".to_owned(), 1),
            (
                2,
                "application/vnd.round-trip.bare+json; charset=utf-8".to_owned(),
                7
            ),
        ],
        "each row comes back with the content type it was appended with, as the same string, \
         and the revision it was appended with"
    );
}
