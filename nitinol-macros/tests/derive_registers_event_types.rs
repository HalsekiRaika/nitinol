//! What `#[derive(Event)]` places in the collection slice.
//!
//! ```gherkin
//!   Scenario: a round-trip with nothing registered by hand (the half that
//!             needs no database)
//!     Given #[derive(Event)] types — a struct, and an enum
//!     When a registry is built from what this binary linked
//!     Then each type is found under its canonical path, with nothing
//!          registered by hand
//!
//!   Scenario: one declaration, one path
//!     Given an enum whose arms carry different payloads
//!     Then the registry answers for the enum and for no path beneath it
//!
//!   Scenario: two families that differ only where a dot is
//!     Given `shop.registry.sub.Leaf` and `shop.registry_sub.Leaf`
//!     When a registry is built from what this binary linked
//!     Then both are found, each as its own event type
//!
//!   Scenario: an entry is the whole declaration
//!     Given derived events, with and without a revision, and a generic one
//!     When the entry each placed is read back
//!     Then it is one entry of kind `Event`, at the declared revision, naming
//!          the content type of the codec the declaration named
//!
//!   Scenario: a derived snapshot is collected beside the events
//!     Given #[derive(Snapshot)] types, with and without a revision
//!     When the entry each placed is read back
//!     Then it is one entry of kind `Snapshot`, at the declared revision,
//!          naming its codec's content type, and it is found under its path
//! ```
//!
//! The derive is still pure sugar for the hand-written `impl Event` — what it
//! writes alongside that impl is the entry a hand-written impl places for
//! itself. `derive_event_equivalence.rs` pins the impl; this file pins the
//! entry, and it is a file of its own because the slice is one per binary: what
//! the registry answers for here has to be exactly what this file derives.
//!
//! A row carries the path of the type that wrote it, so a type is written down
//! once. Which arm of an enum a row holds is the payload's to say, and the
//! codec that reads the payload is the one the declaration named.
//!
//! The generated entry is reached through the umbrella crate, as the rest of
//! the expansion is, so deriving `Event` obliges a user to depend on `nitinol`
//! and on nothing else.
//!
//! The last clause is about the symbol the derive names a declaration by, which
//! this file judges the only way a Rust test can: a symbol two declarations
//! share is a duplicate definition, so a derive that folded the two families
//! below onto one name would leave this binary unable to link at all. What the
//! clause then reads back is that the two are still told apart afterwards.

use bytes::Bytes;
use nitinol::contract::{
    Codec, DeclarationKind, EventRegistryEntry, EventType, Format, MediaType, Snapshot,
};
use nitinol::eventsource::Event;
use nitinol::persistence::{linked_registry, EventRegistry, MaterializedPath, EVENT_REGISTRY};

/// The registry a binary that registered nothing by hand still has.
fn collected() -> &'static EventRegistry {
    linked_registry().expect("the event types this binary derives claim distinct canonical paths")
}

/// The path the declaration of `kind` the registry finds under `path` is
/// written down as.
fn found(
    registry: &EventRegistry,
    kind: DeclarationKind,
    path: &str,
) -> Option<&'static EventType> {
    let path: MaterializedPath = path
        .parse()
        .expect("a fixture path parses as a materialized path");
    registry.lookup(kind, &path).map(EventRegistryEntry::path)
}

// struct with a family

#[derive(Clone, Event)]
#[event(family = "shop.registry", codec = OpenedCodec)]
struct Opened;

struct OpenedCodec;

impl Format for OpenedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Opened> for OpenedCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Opened) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Opened, Self::Error> {
        Ok(Opened)
    }
}

// struct with no family: its canonical path is its type name alone

#[derive(Clone, Event)]
#[event(family = "", codec = UnfamiliedCodec)]
struct Unfamilied;

struct UnfamiliedCodec;

impl Format for UnfamiliedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Unfamilied> for UnfamiliedCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Unfamilied) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Unfamilied, Self::Error> {
        Ok(Unfamilied)
    }
}

// enum: one declaration, written down under one path.

// Arm payloads exist only so the derive has tuple/struct shapes to expand over;
// the tests read the declaration's path, never the field values.
#[allow(dead_code)]
#[derive(Clone, Event)]
#[event(family = "shop.registry", codec = SettledCodec)]
enum Settled {
    Paid { amount: u64 },
    Refunded(u64),
    Cancelled,
}

struct SettledCodec;

impl Format for SettledCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Settled> for SettledCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Settled) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Settled, Self::Error> {
        Ok(Settled::Cancelled)
    }
}

#[test]
fn a_derived_struct_event_is_collected_under_its_canonical_path() {
    let registry = collected();

    assert_eq!(
        found(registry, DeclarationKind::Event, "shop.registry.Opened"),
        Some(Opened::EVENT_TYPE),
        "a derived event is served by the registry with nothing registered by hand, and it is \
         served as the very `EVENT_TYPE` the derive wrote"
    );
}

#[test]
fn a_derived_event_with_no_family_is_collected_under_its_type_name_alone() {
    let registry = collected();

    assert_eq!(
        found(registry, DeclarationKind::Event, "Unfamilied"),
        Some(Unfamilied::EVENT_TYPE),
        "an empty family is carried into the entry verbatim: the path collected is the path the \
         column holds, which for an empty family is the type name alone"
    );
}

#[test]
fn a_derived_enum_is_collected_once_under_the_path_its_rows_carry() {
    let registry = collected();

    assert_eq!(
        found(registry, DeclarationKind::Event, "shop.registry.Settled"),
        Some(Settled::EVENT_TYPE),
        "every row of this enum carries `shop.registry.Settled`, and that is the path the entry \
         has to answer for"
    );

    for arm in ["Paid", "Refunded", "Cancelled"] {
        assert_eq!(
            found(
                registry,
                DeclarationKind::Event,
                &format!("shop.registry.Settled.{arm}")
            ),
            None,
            "an arm is not a declaration: nothing writes `shop.registry.Settled.{arm}` into the \
             column, so nothing may answer for it either — a second entry there would be a second \
             identity for one type"
        );
    }
}

// Two families a `.` apart, carrying one type name between them. The paths
// `shop.registry.sub.Leaf` and `shop.registry_sub.Leaf` are distinct, and `_`
// is an ordinary character in a family — so a derive that wrote a declaration's
// symbol down with the dots replaced would name both of these the same thing.

mod dotted_family {
    use bytes::Bytes;
    use nitinol::contract::{Codec, Format, MediaType};
    use nitinol::eventsource::Event;

    #[derive(Clone, Event)]
    #[event(family = "shop.registry.sub", codec = LeafCodec)]
    pub struct Leaf;

    pub struct LeafCodec;

    impl Format for LeafCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    }

    impl Codec<Leaf> for LeafCodec {
        type Error = std::convert::Infallible;

        fn encode(_event: &Leaf) -> Result<Bytes, Self::Error> {
            Ok(Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<Leaf, Self::Error> {
            Ok(Leaf)
        }
    }
}

mod underscored_family {
    use bytes::Bytes;
    use nitinol::contract::{Codec, Format, MediaType};
    use nitinol::eventsource::Event;

    #[derive(Clone, Event)]
    #[event(family = "shop.registry_sub", codec = LeafCodec)]
    pub struct Leaf;

    pub struct LeafCodec;

    impl Format for LeafCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    }

    impl Codec<Leaf> for LeafCodec {
        type Error = std::convert::Infallible;

        fn encode(_event: &Leaf) -> Result<Bytes, Self::Error> {
            Ok(Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<Leaf, Self::Error> {
            Ok(Leaf)
        }
    }
}

#[test]
fn two_families_a_dot_apart_are_collected_as_the_two_declarations_they_are() {
    let registry = collected();

    assert_ne!(
        dotted_family::Leaf::EVENT_TYPE,
        underscored_family::Leaf::EVENT_TYPE,
        "`shop.registry.sub` and `shop.registry_sub` are two families, and a row carrying one of \
         these paths is restorable as one type only"
    );
    assert_eq!(
        found(registry, DeclarationKind::Event, "shop.registry.sub.Leaf"),
        Some(dotted_family::Leaf::EVENT_TYPE),
        "a family's dots are part of the path a row carries, and the declaration written under \
         that path is the one that answers for it"
    );
    assert_eq!(
        found(registry, DeclarationKind::Event, "shop.registry_sub.Leaf"),
        Some(underscored_family::Leaf::EVENT_TYPE),
        "an underscore is an ordinary character of a family, and the declaration carrying it is \
         its own — not a spelling of the dotted one"
    );
}

#[test]
fn a_type_the_binary_does_not_derive_is_not_collected() {
    let registry = collected();

    assert_eq!(
        found(registry, DeclarationKind::Event, "shop.registry.Withdrawn"),
        None,
        "the derive collects the types it expanded over, not every name in their family"
    );
}

// The entry is the whole declaration: kind, path, revision and content type.

/// The one entry this binary linked for `path`.
///
/// A declaration places one entry, so a second one under the same path would
/// be a second declaration this file never wrote.
fn entry_for(path: &'static EventType) -> &'static EventRegistryEntry {
    let linked: &'static [EventRegistryEntry] = &EVENT_REGISTRY;
    let mut found = linked.iter().filter(|entry| entry.path() == path);
    let entry = found
        .next()
        .unwrap_or_else(|| panic!("the derive places an entry for `{path}`"));
    assert!(
        found.next().is_none(),
        "one declaration places one entry, and `{path}` has more than one"
    );
    entry
}

/// A format whose content type no other fixture here names, so an entry that
/// carries it can only have read it from the codec its declaration named.
struct NullJsonCodec;

impl Format for NullJsonCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/json");
}

impl<T: Default> Codec<T> for NullJsonCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &T) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from_static(b"null"))
    }

    fn decode(_payload: &[u8]) -> Result<T, Self::Error> {
        Ok(T::default())
    }
}

#[derive(Clone, Default, Event)]
#[event(family = "shop.registry", codec = NullJsonCodec, revision = 2)]
struct Reopened;

// `inner` exists only to give the type a parameter; the tests read the entry.
#[allow(dead_code)]
#[derive(Clone, Default, Event)]
#[event(family = "shop.registry", codec = NullJsonCodec, revision = 4)]
struct Tagged<T: Clone + Default + Send + Sync + 'static> {
    inner: T,
}

/// Given a derived event whose attribute names no revision, When its entry is
/// read back, Then it is an `Event` entry at revision 1, carrying the path the
/// type declares, the declaring type, and its codec's content type.
#[test]
fn a_derived_event_entry_carries_the_default_revision_and_its_codec_content_type() {
    let entry = entry_for(Opened::EVENT_TYPE);

    assert_eq!(entry.kind(), DeclarationKind::Event);
    assert_eq!(entry.revision(), 1);
    assert_eq!(entry.revision(), <Opened as Event>::REVISION);
    assert_eq!(entry.content_type(), <OpenedCodec as Format>::CONTENT_TYPE);
    assert!(
        entry.declared_by().ends_with("::Opened"),
        "the entry names the declaring type, and it named {:?}",
        entry.declared_by()
    );
}

/// Given a derived event that names a revision and a JSON codec, When its entry
/// is read back, Then the entry carries that revision and that content type —
/// both read from the declaration, neither defaulted.
#[test]
fn a_derived_event_entry_carries_the_revision_and_content_type_it_declared() {
    let entry = entry_for(Reopened::EVENT_TYPE);

    assert_eq!(entry.kind(), DeclarationKind::Event);
    assert_eq!(entry.revision(), 2);
    assert_eq!(entry.revision(), <Reopened as Event>::REVISION);
    assert_eq!(entry.content_type(), MediaType::new("application/json"));
}

/// Given a generic derived event, When its entry is read back, Then there is
/// one entry for the declaration, carrying its revision and its codec's
/// content type — neither depends on the type parameter.
#[test]
fn a_generic_derived_event_places_one_entry_for_the_declaration() {
    let entry = entry_for(<Tagged<u32> as Event>::EVENT_TYPE);

    assert_eq!(entry.kind(), DeclarationKind::Event);
    assert_eq!(entry.revision(), 4);
    assert_eq!(entry.revision(), <Tagged<u64> as Event>::REVISION);
    assert_eq!(
        entry.content_type(),
        <NullJsonCodec as Format>::CONTENT_TYPE
    );
}

// Snapshots: the same machinery as an event.

/// A snapshot value at its first wire shape.
#[derive(Default, Snapshot)]
#[snapshot(family = "shop.registry.snapshot", codec = LedgerSnapshotCodec)]
struct LedgerSnapshot(u64);

/// A snapshot value at a raised revision, written in JSON.
#[derive(Default, Snapshot)]
#[snapshot(family = "shop.registry.snapshot", codec = NullJsonCodec, revision = 5)]
struct CursorSnapshot;

struct LedgerSnapshotCodec;

impl Format for LedgerSnapshotCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<LedgerSnapshot> for LedgerSnapshotCodec {
    type Error = std::convert::Infallible;

    fn encode(value: &LedgerSnapshot) -> Result<Bytes, Self::Error> {
        Ok(Bytes::copy_from_slice(&value.0.to_be_bytes()))
    }

    fn decode(payload: &[u8]) -> Result<LedgerSnapshot, Self::Error> {
        let mut buf = [0u8; 8];
        let taken = payload.len().min(8);
        buf[..taken].copy_from_slice(&payload[..taken]);
        Ok(LedgerSnapshot(u64::from_be_bytes(buf)))
    }
}

/// Given a derived snapshot that names no revision, When its entry is read
/// back, Then it is one `Snapshot` entry at revision 1, under the snapshot
/// type's path, naming its codec's content type.
#[test]
fn a_derived_snapshot_entry_is_of_kind_snapshot_and_names_its_codec_content_type() {
    let entry = entry_for(LedgerSnapshot::SNAPSHOT_TYPE);

    assert_eq!(entry.kind(), DeclarationKind::Snapshot);
    assert_eq!(entry.revision(), 1);
    assert_eq!(
        entry.content_type(),
        <LedgerSnapshotCodec as Format>::CONTENT_TYPE
    );
    assert!(
        entry.declared_by().ends_with("::LedgerSnapshot"),
        "the entry names the declaring type, and it named {:?}",
        entry.declared_by()
    );
}

/// Given a derived snapshot that names a revision and a JSON codec, When its
/// entry is read back, Then it carries both.
#[test]
fn a_derived_snapshot_entry_carries_the_revision_and_content_type_it_declared() {
    let entry = entry_for(CursorSnapshot::SNAPSHOT_TYPE);

    assert_eq!(entry.kind(), DeclarationKind::Snapshot);
    assert_eq!(entry.revision(), 5);
    assert_eq!(entry.revision(), <CursorSnapshot as Snapshot>::REVISION);
    assert_eq!(entry.content_type(), MediaType::new("application/json"));
}

/// Given derived snapshots beside derived events, When the registry is built
/// from what this binary linked, Then it builds, and each snapshot is found
/// under its kind and the path of the snapshot type it declares.
#[test]
fn a_derived_snapshot_path_is_collected_beside_the_event_paths() {
    let registry = collected();

    assert_eq!(
        found(
            registry,
            DeclarationKind::Snapshot,
            "shop.registry.snapshot.LedgerSnapshot"
        ),
        Some(LedgerSnapshot::SNAPSHOT_TYPE)
    );
    assert_eq!(
        found(
            registry,
            DeclarationKind::Snapshot,
            "shop.registry.snapshot.CursorSnapshot"
        ),
        Some(CursorSnapshot::SNAPSHOT_TYPE)
    );
}
