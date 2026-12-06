//! What a stored row states about itself, and what a reader does with it
//! before decoding.
//!
//! ```gherkin
//!   Scenario: a row is checked against the declaration before it is decoded
//!     Given a row carrying a content type and a revision
//!     When it is verified against a declaration
//!     Then it passes only when the content type is the same string and the
//!          revision is the same number
//!     And a different content type is `ContentTypeMismatch`, checked first
//!     And a different revision, older or newer, is `UnsupportedRevision`
//!
//!   Scenario: decoding a row
//!     Given a row of a declared event
//!     When it is decoded through the envelope
//!     Then a row that fails verification never reaches the codec
//!     And a row that passes and still cannot be read is `Decode`
//!
//!   Scenario: a snapshot is current only when all three agree
//!     Given a stored snapshot
//!     Then it is current only when its type, its content type and its
//!          revision are the ones the snapshot value declares
//!
//!   Scenario: the writing side fills the envelope from the declaration
//!     Given an event declaring a content type through its codec and a revision
//!     When a row is built with `AppendingEvent::of`
//!     Then the row carries that path, that content type and that revision
//!
//!   Scenario: the in-memory stores keep what they were handed
//!     Given rows and a snapshot carrying their envelopes
//!     When they are read back
//!     Then each one carries the envelope it was written with
//! ```

use bytes::Bytes;
use futures_util::TryStreamExt;
use jiff::Timestamp;
use nitinol_contract::{Codec, Event, Format, MediaType, Snapshot};
use nitinol_persistence::envelope::{decode_event, snapshot_is_current, verify};
use nitinol_persistence::error::LoadError;
use nitinol_persistence::store::{
    EventStore, InMemoryEventStore, InMemorySnapshotStore, SnapshotStore,
};
use nitinol_persistence::{
    AggregateId, AppendingEvent, EventType, Family, LoadQuery, LoadedEvent, MaterializedPath,
    PersistedSnapshot, TypeName,
};

const PRICED: EventType = EventType::new(Family::new("envelope.test"), TypeName::new("Priced"));
const GUARDED: EventType = EventType::new(Family::new("envelope.test"), TypeName::new("Guarded"));
const TALLY: EventType = EventType::new(Family::new("envelope.test"), TypeName::new("Tally"));

/// A media type no declaration in this file names, so a row carrying it is a
/// row of some other format.
const OTHER_FORMAT: &str = "application/cbor";

const STREAM: &str = "envelope-stream";
const GLOBAL_SEQUENCE: u64 = 40;

/// A format that writes a number as its decimal text.
struct Decimal;

impl Format for Decimal {
    const CONTENT_TYPE: MediaType = MediaType::new("application/json");
}

#[derive(Debug, Clone, PartialEq)]
struct Priced(u64);

/// Declared at a raised revision, so a reader that only ever compared with 1,
/// or a writer that only ever wrote 1, is seen.
impl Event for Priced {
    const EVENT_TYPE: EventType = PRICED;
    const REVISION: u32 = 2;

    type Codec = Decimal;
}

impl Codec<Priced> for Decimal {
    type Error = std::num::ParseIntError;

    fn encode(value: &Priced) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_string()))
    }

    fn decode(payload: &[u8]) -> Result<Priced, Self::Error> {
        String::from_utf8_lossy(payload).parse().map(Priced)
    }
}

/// A format whose decoder must not be reached: a row that failed verification
/// and still got here would end the test with this panic.
struct Untouchable;

impl Format for Untouchable {
    const CONTENT_TYPE: MediaType = MediaType::new("application/json");
}

#[derive(Debug, Clone)]
struct Guarded;

impl Event for Guarded {
    const EVENT_TYPE: EventType = GUARDED;

    type Codec = Untouchable;
}

impl Codec<Guarded> for Untouchable {
    type Error = std::convert::Infallible;

    fn encode(_: &Guarded) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_: &[u8]) -> Result<Guarded, Self::Error> {
        panic!("a row that failed verification reached the codec")
    }
}

/// A snapshot value at a raised revision, in a format of its own.
struct Tally(u64);

struct TallyFormat;

impl Format for TallyFormat {
    const CONTENT_TYPE: MediaType = MediaType::new("application/vnd.envelope.tally+json");
}

impl Codec<Tally> for TallyFormat {
    type Error = std::convert::Infallible;

    fn encode(value: &Tally) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(_: &[u8]) -> Result<Tally, Self::Error> {
        Ok(Tally(0))
    }
}

impl Snapshot for Tally {
    const SNAPSHOT_TYPE: EventType = TALLY;
    const REVISION: u32 = 3;

    type Codec = TallyFormat;
}

fn instant() -> Timestamp {
    Timestamp::from_second(1_700_000_000)
        .expect("a second count inside the supported range is a timestamp")
}

/// A row of `event_type` carrying `content_type` and `revision`, at a stream
/// and a global position the errors are expected to name.
fn row(
    event_type: EventType,
    content_type: &str,
    revision: u32,
    payload: &'static [u8],
) -> LoadedEvent {
    LoadedEvent {
        stream_key: STREAM.to_owned(),
        sequence: 3,
        global_sequence: GLOBAL_SEQUENCE,
        event_type: event_type.to_path(),
        content_type: content_type.to_owned(),
        revision,
        payload: Bytes::from_static(payload),
        occurred_at: instant(),
    }
}

/// A row of `Priced` carrying exactly what `Priced` declares.
fn declared_priced_row(payload: &'static [u8]) -> LoadedEvent {
    row(
        PRICED,
        Decimal::CONTENT_TYPE.as_str(),
        Priced::REVISION,
        payload,
    )
}

fn snapshot(
    snapshot_type: MaterializedPath,
    content_type: &str,
    revision: u32,
) -> PersistedSnapshot {
    PersistedSnapshot {
        aggregate_id: AggregateId::new("envelope-aggregate"),
        sequence: 9,
        payload: Bytes::from_static(&[0, 0, 0, 0, 0, 0, 0, 9]),
        created_at: instant(),
        snapshot_type,
        content_type: content_type.to_owned(),
        revision,
    }
}

// verify

#[test]
fn a_row_carrying_the_declared_content_type_and_revision_is_verified() {
    let verified = verify(
        &declared_priced_row(b"12"),
        Decimal::CONTENT_TYPE,
        Priced::REVISION,
    );

    assert!(
        verified.is_ok(),
        "a row stating the declaration's own content type and revision passes, got {verified:?}"
    );
}

#[test]
fn a_row_of_another_content_type_is_a_content_type_mismatch_naming_the_row() {
    let verified = verify(
        &row(PRICED, OTHER_FORMAT, Priced::REVISION, b"12"),
        Decimal::CONTENT_TYPE,
        Priced::REVISION,
    );

    match verified {
        Err(LoadError::ContentTypeMismatch {
            event_type,
            stream_key,
            global_sequence,
            stored,
            expected,
        }) => {
            assert_eq!(
                (event_type, stream_key.as_str(), global_sequence),
                (PRICED.to_path(), STREAM, GLOBAL_SEQUENCE),
                "the mismatch names the type, the stream and the global position of the row"
            );
            assert_eq!(
                stored, OTHER_FORMAT,
                "the mismatch carries what the row stated"
            );
            assert_eq!(
                expected,
                Decimal::CONTENT_TYPE,
                "the mismatch carries what the declaration states"
            );
        }
        other => panic!("a row of another format is `ContentTypeMismatch`, got {other:?}"),
    }
}

/// Content types are compared as the strings they are: a row whose content
/// type differs from the declaration's in case alone is of another format as
/// far as the reader can tell.
#[test]
fn a_content_type_differing_only_in_case_is_a_mismatch() {
    let verified = verify(
        &row(PRICED, "Application/JSON", Priced::REVISION, b"12"),
        Decimal::CONTENT_TYPE,
        Priced::REVISION,
    );

    assert!(
        matches!(verified, Err(LoadError::ContentTypeMismatch { .. })),
        "the comparison is exact string equality, with no case folding, got {verified:?}"
    );
}

/// A parameter is part of the content type the row states: comparing only the
/// `type/subtype` essence would let a row of another parameterisation through.
#[test]
fn a_content_type_with_a_parameter_the_declaration_lacks_is_a_mismatch() {
    let verified = verify(
        &row(
            PRICED,
            "application/json; charset=utf-8",
            Priced::REVISION,
            b"12",
        ),
        Decimal::CONTENT_TYPE,
        Priced::REVISION,
    );

    assert!(
        matches!(verified, Err(LoadError::ContentTypeMismatch { .. })),
        "the whole string is compared, parameters included, got {verified:?}"
    );
}

#[test]
fn a_row_of_another_revision_is_an_unsupported_revision_naming_the_row() {
    for stored_revision in [Priced::REVISION + 1, Priced::REVISION - 1] {
        let verified = verify(
            &row(
                PRICED,
                Decimal::CONTENT_TYPE.as_str(),
                stored_revision,
                b"12",
            ),
            Decimal::CONTENT_TYPE,
            Priced::REVISION,
        );

        match verified {
            Err(LoadError::UnsupportedRevision {
                event_type,
                stream_key,
                global_sequence,
                stored,
                supported,
            }) => {
                assert_eq!(
                    (event_type, stream_key.as_str(), global_sequence),
                    (PRICED.to_path(), STREAM, GLOBAL_SEQUENCE),
                    "the refusal names the type, the stream and the global position of the row"
                );
                assert_eq!(
                    (stored, supported),
                    (stored_revision, Priced::REVISION),
                    "the refusal carries the revision the row stated and the one the \
                     declaration supports"
                );
            }
            other => panic!(
                "a row at revision {stored_revision} read by a declaration at revision {} \
                 is `UnsupportedRevision`, got {other:?}",
                Priced::REVISION
            ),
        }
    }
}

#[test]
fn a_row_differing_in_both_is_reported_as_a_content_type_mismatch() {
    let verified = verify(
        &row(PRICED, OTHER_FORMAT, Priced::REVISION + 1, b"12"),
        Decimal::CONTENT_TYPE,
        Priced::REVISION,
    );

    assert!(
        matches!(verified, Err(LoadError::ContentTypeMismatch { .. })),
        "the content type is compared before the revision, got {verified:?}"
    );
}

#[test]
fn each_refusal_names_both_values_in_its_message() {
    let mismatch = verify(
        &row(PRICED, OTHER_FORMAT, Priced::REVISION, b"12"),
        Decimal::CONTENT_TYPE,
        Priced::REVISION,
    )
    .expect_err("a row of another format is refused")
    .to_string();
    assert!(
        mismatch.contains(OTHER_FORMAT) && mismatch.contains(Decimal::CONTENT_TYPE.as_str()),
        "the content type mismatch names the stored and the expected content type, got {mismatch:?}"
    );

    let unsupported = verify(
        &row(PRICED, Decimal::CONTENT_TYPE.as_str(), 7, b"12"),
        Decimal::CONTENT_TYPE,
        Priced::REVISION,
    )
    .expect_err("a row of another revision is refused")
    .to_string();
    assert!(
        unsupported.contains('7') && unsupported.contains(&Priced::REVISION.to_string()),
        "the revision refusal names the stored and the supported revision, got {unsupported:?}"
    );
}

// decode_event

#[test]
fn a_verified_row_is_decoded_by_the_declarations_codec() {
    let decoded = decode_event::<Priced>(&declared_priced_row(b"12"));

    assert_eq!(
        decoded.expect("a verified, readable row decodes"),
        Priced(12)
    );
}

#[test]
fn a_row_that_fails_verification_never_reaches_the_codec() {
    let other_format = decode_event::<Guarded>(&row(GUARDED, OTHER_FORMAT, 1, b"{}"));
    assert!(
        matches!(other_format, Err(LoadError::ContentTypeMismatch { .. })),
        "a row of another format is refused before decoding, got {other_format:?}"
    );

    let newer =
        decode_event::<Guarded>(&row(GUARDED, Untouchable::CONTENT_TYPE.as_str(), 2, b"{}"));
    assert!(
        matches!(newer, Err(LoadError::UnsupportedRevision { .. })),
        "a row of a newer revision is refused before decoding, got {newer:?}"
    );
}

#[test]
fn a_verified_row_the_codec_cannot_read_is_a_decode_error_naming_the_row() {
    match decode_event::<Priced>(&declared_priced_row(b"not a number")) {
        Err(LoadError::Decode {
            event_type,
            stream_key,
            global_sequence,
            source,
        }) => {
            assert_eq!(
                (event_type, stream_key.as_str(), global_sequence),
                (PRICED.to_path(), STREAM, GLOBAL_SEQUENCE),
                "the decode error names the type, the stream and the global position of the row"
            );
            assert!(
                source.downcast_ref::<std::num::ParseIntError>().is_some(),
                "the decode error carries the codec's own error as its source, got {source}"
            );
        }
        other => panic!("a verified row its codec cannot read is `Decode`, got {other:?}"),
    }
}

// snapshot_is_current

#[test]
fn a_snapshot_stating_the_declared_type_content_type_and_revision_is_current() {
    assert!(snapshot_is_current::<Tally>(&snapshot(
        TALLY.to_path(),
        TallyFormat::CONTENT_TYPE.as_str(),
        Tally::REVISION,
    )));
}

#[test]
fn a_snapshot_of_another_type_is_not_current() {
    let sibling = EventType::new(Family::new("envelope.test"), TypeName::new("Other"));

    assert!(!snapshot_is_current::<Tally>(&snapshot(
        sibling.to_path(),
        TallyFormat::CONTENT_TYPE.as_str(),
        Tally::REVISION,
    )));
}

#[test]
fn a_snapshot_of_another_content_type_is_not_current() {
    assert!(!snapshot_is_current::<Tally>(&snapshot(
        TALLY.to_path(),
        OTHER_FORMAT,
        Tally::REVISION,
    )));
}

#[test]
fn a_snapshot_of_another_revision_is_not_current() {
    for stored_revision in [Tally::REVISION - 1, Tally::REVISION + 1] {
        assert!(
            !snapshot_is_current::<Tally>(&snapshot(
                TALLY.to_path(),
                TallyFormat::CONTENT_TYPE.as_str(),
                stored_revision,
            )),
            "a snapshot at revision {stored_revision} is not current for a declaration at {}",
            Tally::REVISION
        );
    }
}

// AppendingEvent::of

#[test]
fn a_row_built_from_a_declaration_carries_its_path_content_type_and_revision() {
    let payload = Bytes::from_static(b"12");

    let appending = AppendingEvent::of::<Priced>(5, payload.clone(), instant());

    assert_eq!(appending.sequence, 5);
    assert_eq!(appending.event_type, PRICED);
    assert_eq!(
        appending.content_type,
        Decimal::CONTENT_TYPE,
        "the content type is the one the event's codec names"
    );
    assert_eq!(
        appending.revision, 2,
        "the revision is the one the event declares, not the default"
    );
    assert_eq!(appending.payload, payload);
    assert_eq!(appending.occurred_at, instant());
}

// The in-memory stores

#[tokio::test]
async fn the_in_memory_event_store_gives_back_the_envelope_each_row_was_appended_with() {
    let store = InMemoryEventStore::default();
    let raw = EventType::new(Family::new("envelope.test"), TypeName::new("Raw"));
    store
        .append(
            STREAM,
            vec![
                AppendingEvent::of::<Priced>(1, Bytes::from_static(b"12"), instant()),
                AppendingEvent {
                    sequence: 2,
                    event_type: raw,
                    content_type: MediaType::new("application/octet-stream"),
                    revision: 1,
                    payload: Bytes::from_static(b"raw"),
                    occurred_at: instant(),
                },
            ],
        )
        .await
        .expect("appending two rows to an empty stream succeeds");

    let loaded: Vec<LoadedEvent> = store
        .load(LoadQuery::by_stream(STREAM))
        .await
        .expect("loading from the reference implementation succeeds")
        .try_collect()
        .await
        .expect("collecting a loaded stream succeeds");

    let envelopes: Vec<(MaterializedPath, String, u32)> = loaded
        .into_iter()
        .map(|row| (row.event_type, row.content_type, row.revision))
        .collect();
    assert_eq!(
        envelopes,
        vec![
            (PRICED.to_path(), "application/json".to_owned(), 2),
            (raw.to_path(), "application/octet-stream".to_owned(), 1),
        ],
        "each row comes back with the content type and revision it was appended with"
    );
}

#[tokio::test]
async fn the_in_memory_snapshot_store_gives_back_the_envelope_a_snapshot_was_saved_with() {
    let store = InMemorySnapshotStore::default();
    let saved = snapshot(
        TALLY.to_path(),
        TallyFormat::CONTENT_TYPE.as_str(),
        Tally::REVISION,
    );
    let aggregate_id = saved.aggregate_id.clone();
    store
        .save(saved)
        .await
        .expect("saving to the reference implementation succeeds");

    let loaded = store
        .load_latest(&aggregate_id)
        .await
        .expect("loading from the reference implementation succeeds")
        .expect("the saved snapshot is found");

    assert_eq!(
        (loaded.snapshot_type, loaded.content_type, loaded.revision),
        (
            TALLY.to_path(),
            "application/vnd.envelope.tally+json".to_owned(),
            3
        ),
        "the snapshot comes back with the type, content type and revision it was saved with"
    );
}
