//! Behavioral equivalence tests for `#[derive(Snapshot)]`.
//!
//! A snapshot gets the same machinery as an event, and the derive is the same
//! kind of sugar: its expansion must agree with a hand-written `impl Snapshot`
//! on the three things the trait states.
//!
//! - `SNAPSHOT_TYPE` — the attribute's family and the type's own identifier,
//!   by the same naming rule an event follows.
//! - `REVISION` — 1 unless the attribute names another number.
//! - `Codec` — exactly the type `#[snapshot(codec = ...)]` named. `codec_of`
//!   below is satisfiable by the one associated type only, so a derive that
//!   substituted, defaulted or inferred a codec fails to compile here.
//!
//! The trait and the derive are reached through one path,
//! `nitinol::contract::Snapshot` (trait in the type namespace, derive in the
//! macro namespace), and the same pair is reachable as
//! `nitinol::eventsource::Snapshot`.

use bytes::Bytes;
use nitinol::contract::{Codec, EventType, Family, Format, MediaType, Snapshot, TypeName};

/// Passes only if `S`'s associated codec *is* `C`.
fn codec_of<S, C>()
where
    S: Snapshot<Codec = C>,
{
}

/// One format for every snapshot value here; the file is about the
/// declaration, not about the bytes.
struct StateCodec;

impl Format for StateCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl<T: Default> Codec<T> for StateCodec {
    type Error = std::convert::Infallible;

    fn encode(_value: &T) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<T, Self::Error> {
        Ok(T::default())
    }
}

// Derived

#[derive(Default, Snapshot)]
#[snapshot(family = "shop.order.snapshot", codec = StateCodec)]
struct OrderState {
    _total: u64,
}

// The arms exist so the derive has an enum to expand over; the tests read the
// declaration, never a value.
#[allow(dead_code)]
#[derive(Default, Snapshot)]
#[snapshot(family = "shop.order.snapshot", codec = StateCodec, revision = 3)]
enum OrderPhase {
    #[default]
    Open,
    Closed,
}

#[derive(Default, Snapshot)]
#[snapshot(family = "", codec = StateCodec)]
struct Unfamilied;

// Hand-written

#[derive(Default)]
struct HandOrderState {
    _total: u64,
}

impl Snapshot for HandOrderState {
    const SNAPSHOT_TYPE: EventType = EventType::new(
        Family::new("shop.order.snapshot"),
        TypeName::new("HandOrderState"),
    );

    type Codec = StateCodec;
}

#[derive(Default)]
struct HandOrderPhase;

impl Snapshot for HandOrderPhase {
    const SNAPSHOT_TYPE: EventType = EventType::new(
        Family::new("shop.order.snapshot"),
        TypeName::new("HandOrderPhase"),
    );
    const REVISION: u32 = 3;

    type Codec = StateCodec;
}

/// Given a derived struct snapshot, When `SNAPSHOT_TYPE` is read, Then it is
/// the hand-written `EventType::new(Family::new(family), TypeName::new(<ident>))`.
#[test]
fn a_derived_struct_snapshot_type_is_the_family_and_the_type_identifier() {
    assert_eq!(
        OrderState::SNAPSHOT_TYPE,
        EventType::new(
            Family::new("shop.order.snapshot"),
            TypeName::new("OrderState")
        )
    );
}

/// Given a derived enum snapshot, When `SNAPSHOT_TYPE` is read, Then it is
/// named after the enum — the same shape a struct gets.
#[test]
fn a_derived_enum_snapshot_type_is_named_after_the_enum() {
    assert_eq!(
        OrderPhase::SNAPSHOT_TYPE,
        EventType::new(
            Family::new("shop.order.snapshot"),
            TypeName::new("OrderPhase")
        )
    );
}

/// Given a derived snapshot with an explicitly empty family, When its path is
/// rendered, Then it is the type name alone.
#[test]
fn a_derived_snapshot_with_an_empty_family_keeps_it_empty() {
    assert_eq!(Unfamilied::SNAPSHOT_TYPE.family(), Family::new(""));
    assert_eq!(Unfamilied::SNAPSHOT_TYPE.to_string(), "Unfamilied");
}

/// Given a derived snapshot whose attribute names no revision, When `REVISION`
/// is read, Then it is 1, as for a hand-written impl that states none.
#[test]
fn a_derived_snapshot_without_a_revision_is_at_the_default_revision() {
    assert_eq!(<HandOrderState as Snapshot>::REVISION, 1);
    assert_eq!(
        <OrderState as Snapshot>::REVISION,
        <HandOrderState as Snapshot>::REVISION
    );
    assert_eq!(<Unfamilied as Snapshot>::REVISION, 1);
}

/// Given a derived snapshot naming `revision = 3`, When `REVISION` is read,
/// Then it is 3, as for a hand-written impl that states 3.
#[test]
fn a_derived_snapshot_with_a_revision_is_at_that_revision() {
    assert_eq!(<OrderPhase as Snapshot>::REVISION, 3);
    assert_eq!(
        <OrderPhase as Snapshot>::REVISION,
        <HandOrderPhase as Snapshot>::REVISION
    );
}

/// Given each derived and hand-written snapshot, When its codec is read back at
/// the type level, Then it is the type the attribute (or the impl) named.
#[test]
fn the_codec_is_the_type_the_attribute_named() {
    codec_of::<OrderState, StateCodec>();
    codec_of::<OrderPhase, StateCodec>();
    codec_of::<Unfamilied, StateCodec>();
    codec_of::<HandOrderState, StateCodec>();
    codec_of::<HandOrderPhase, StateCodec>();
}

#[derive(Default, nitinol::eventsource::Snapshot)]
#[snapshot(family = "shop.order.snapshot", codec = StateCodec)]
struct ThroughEventsource;

fn requires_contract_snapshot<S: nitinol::contract::Snapshot>() {}
fn requires_eventsource_snapshot<S: nitinol::eventsource::Snapshot>() {}

/// Given a snapshot derived through the eventsource path, When it is used where
/// the contract path's trait is required, Then it satisfies the bound — the
/// two paths name one trait and one derive.
#[test]
fn the_eventsource_path_names_the_same_trait_and_derive() {
    requires_contract_snapshot::<ThroughEventsource>();
    requires_eventsource_snapshot::<ThroughEventsource>();
    requires_eventsource_snapshot::<OrderState>();
    assert_eq!(
        <ThroughEventsource as Snapshot>::SNAPSHOT_TYPE.to_string(),
        "shop.order.snapshot.ThroughEventsource"
    );
}
