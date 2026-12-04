//! What a declaration names besides its path: the revision of its wire shape,
//! and — through its codec — the content type that wire shape is written in.
//!
//! - `Event::REVISION` and `Snapshot::REVISION` default to 1, and a declaration
//!   that raises its revision states the new number itself.
//! - The content type is the format's: `Codec<T>` has `Format` as a supertrait,
//!   so the content type of whatever an event or a snapshot names is reachable
//!   from `E: Event` or `S: Snapshot` alone. The generic functions below call
//!   nothing but the associated constant, so they compile if and only if the
//!   traits carry that bound.
//! - One format type names one content type, whichever value it writes.
//!
//! Every impl here is written by hand: `nitinol-contract` does not depend on
//! `nitinol-macros`, and the derives are pinned in that crate's own suite.

use bytes::Bytes;
use nitinol_contract::{Codec, Event, EventType, Family, Format, MediaType, Snapshot, TypeName};

const OCTETS: MediaType = MediaType::new("application/octet-stream");
const JSON_TEXT: MediaType = MediaType::new("application/json");

/// A format that writes nothing at all, for whichever value it is asked to.
struct EmptyFormat;

impl Format for EmptyFormat {
    const CONTENT_TYPE: MediaType = OCTETS;
}

impl<T: Default> Codec<T> for EmptyFormat {
    type Error = std::convert::Infallible;

    fn encode(_value: &T) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<T, Self::Error> {
        Ok(T::default())
    }
}

/// A second format, so a content type read back can be told apart from the
/// first one's.
struct TextFormat;

impl Format for TextFormat {
    const CONTENT_TYPE: MediaType = JSON_TEXT;
}

impl Codec<Renamed> for TextFormat {
    type Error = std::convert::Infallible;

    fn encode(_value: &Renamed) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from_static(b"{}"))
    }

    fn decode(_payload: &[u8]) -> Result<Renamed, Self::Error> {
        Ok(Renamed)
    }
}

// Events

/// An event that never changed shape, and so states no revision.
#[derive(Clone, Default)]
struct Opened;

impl Event for Opened {
    const EVENT_TYPE: EventType =
        EventType::new(Family::new("shop.order"), TypeName::new("Opened"));

    type Codec = EmptyFormat;
}

/// An event whose wire shape changed incompatibly twice since it was first
/// written.
#[derive(Clone, Default)]
struct Renamed;

impl Event for Renamed {
    const EVENT_TYPE: EventType =
        EventType::new(Family::new("shop.order"), TypeName::new("Renamed"));
    const REVISION: u32 = 3;

    type Codec = TextFormat;
}

// Snapshots

/// A snapshot value that never changed shape.
#[derive(Default)]
struct OrderState;

impl Snapshot for OrderState {
    const SNAPSHOT_TYPE: EventType = EventType::new(
        Family::new("shop.order.snapshot"),
        TypeName::new("OrderState"),
    );

    type Codec = EmptyFormat;
}

/// A snapshot value at a raised revision.
#[derive(Default)]
struct LedgerState;

impl Snapshot for LedgerState {
    const SNAPSHOT_TYPE: EventType = EventType::new(
        Family::new("shop.ledger.snapshot"),
        TypeName::new("LedgerState"),
    );
    const REVISION: u32 = 2;

    type Codec = EmptyFormat;
}

/// Reads an event's content type with nothing but `E: Event` in hand.
fn event_content_type<E: Event>() -> MediaType {
    <E::Codec as Format>::CONTENT_TYPE
}

/// Reads a snapshot's content type with nothing but `S: Snapshot` in hand.
fn snapshot_content_type<S: Snapshot>() -> MediaType {
    <S::Codec as Format>::CONTENT_TYPE
}

/// Given an event that states no revision, When its revision is read, Then it
/// is 1 — the first wire shape a declaration has.
#[test]
fn an_event_that_states_no_revision_is_at_revision_one() {
    assert_eq!(<Opened as Event>::REVISION, 1);
}

/// Given an event that states a revision, When it is read, Then it is the
/// number stated, not the default.
#[test]
fn an_event_that_states_a_revision_is_at_that_revision() {
    assert_eq!(<Renamed as Event>::REVISION, 3);
}

/// Given a snapshot value that states no revision, When its revision is read,
/// Then it is 1, as for an event.
#[test]
fn a_snapshot_that_states_no_revision_is_at_revision_one() {
    assert_eq!(<OrderState as Snapshot>::REVISION, 1);
}

/// Given a snapshot value that states a revision, When it is read, Then it is
/// the number stated.
#[test]
fn a_snapshot_that_states_a_revision_is_at_that_revision() {
    assert_eq!(<LedgerState as Snapshot>::REVISION, 2);
}

/// Given an event, When its content type is read through the codec it names,
/// Then it is that codec's format's content type — each event gets its own
/// codec's answer, not a shared one.
#[test]
fn an_event_names_its_content_type_through_its_codec() {
    assert_eq!(event_content_type::<Opened>(), OCTETS);
    assert_eq!(event_content_type::<Renamed>(), JSON_TEXT);
}

/// Given a snapshot value, When its content type is read through the codec it
/// names, Then it is that codec's format's content type.
#[test]
fn a_snapshot_names_its_content_type_through_its_codec() {
    assert_eq!(snapshot_content_type::<OrderState>(), OCTETS);
}

/// Given one format used for an event and for a snapshot, When the content type
/// is read through each, Then it is one value — it belongs to the format, not
/// to the pair of a format and what it writes.
#[test]
fn one_format_names_one_content_type_whatever_it_writes() {
    assert_eq!(
        event_content_type::<Opened>(),
        snapshot_content_type::<OrderState>()
    );
    assert_eq!(
        snapshot_content_type::<OrderState>(),
        snapshot_content_type::<LedgerState>()
    );
}
