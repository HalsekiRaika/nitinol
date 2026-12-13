//! The `nitinol` reserved namespace — one law, two enforcement points, one
//! definition.
//!
//! The law is part of the identity a domain promises the machinery: `nitinol`
//! and everything beneath it belong to the framework, so a domain names neither
//! an event type nor a stream key there. The root and the boundary rule are
//! defined once, beside [`EventType`], and both enforcement points read them
//! from here. This file fixes the event-type side, which is enforced by
//! [`EventType::new`] while the constant that holds a declaration is evaluated.
//! The stream-key side is enforced where identifiers are built, and is fixed by
//! `nitinol-persistence`'s own `reserved_namespace` tests.
//!
//! Only the declaring entrance refuses the namespace. The runtime entrances,
//! [`EventType::try_from_str`] and `str::parse::<MaterializedPath>()`, check the
//! shape alone: a stored row may legitimately carry a framework record's path.
//!
//! The boundary is the same one [`EventType::is_within`] uses: `nitinol` is
//! reserved as a *path root*, so `nitinol.saga` is inside it while `nitinolx` is
//! a different name that merely starts with the same letters. A
//! `starts_with("nitinol")` check would confiscate user names the law never
//! claimed.

use nitinol_contract::__private::{reserved_event_registry_entry, reserved_event_type};
use nitinol_contract::{
    is_within_reserved_namespace, DeclarationKind, EventRegistryEntry, EventType, MaterializedPath,
    MediaType, RESERVED_NAMESPACE,
};

/// Names inside the reserved namespace, and names outside it that a naive
/// prefix test would wrongly claim.
///
/// `""` is listed as outside: an empty family is an explicit, supported value
/// on the event-type side, so the shared predicate must not reject it.
const CLASSIFICATION: &[(&str, bool)] = &[
    ("nitinol", true),
    ("nitinol.saga", true),
    ("nitinol.saga.dead_letter", true),
    ("nitinolx", false),
    ("nitinol-1", false),
    ("nitinol_saga", false),
    ("my.nitinol", false),
    ("order-7", false),
    ("", false),
];

#[test]
fn the_reserved_namespace_is_the_nitinol_path_root() {
    assert_eq!(
        RESERVED_NAMESPACE, "nitinol",
        "the reserved namespace's name is public contract: it is what user code \
         must avoid and what a rejection names"
    );
}

#[test]
fn reserved_namespace_membership_is_decided_on_segment_boundaries() {
    for (candidate, reserved) in CLASSIFICATION {
        assert_eq!(
            is_within_reserved_namespace(candidate),
            *reserved,
            "{candidate:?} must{} be inside the reserved namespace",
            if *reserved { "" } else { " not" }
        );
    }
}

// The predicate is evaluated while a `const` is being evaluated, because that is
// where a declaration is refused: `EventType::new` runs inside the initializer
// of a `static`/`const`, and a refusal there is a compile error rather than a
// condition a running deployment discovers. These constants stop compiling if
// the predicate stops being const-evaluable.

const ROOT_IS_INSIDE: bool = is_within_reserved_namespace(RESERVED_NAMESPACE);
const A_NAME_BENEATH_IS_INSIDE: bool = is_within_reserved_namespace("nitinol.saga");
const A_LOOKALIKE_IS_OUTSIDE: bool = is_within_reserved_namespace("nitinolx");
const THE_EMPTY_FAMILY_IS_OUTSIDE: bool = is_within_reserved_namespace("");

#[test]
fn the_boundary_answers_the_same_while_a_const_is_being_evaluated() {
    for (const_answer, candidate) in [
        (ROOT_IS_INSIDE, RESERVED_NAMESPACE),
        (A_NAME_BENEATH_IS_INSIDE, "nitinol.saga"),
        (A_LOOKALIKE_IS_OUTSIDE, "nitinolx"),
        (THE_EMPTY_FAMILY_IS_OUTSIDE, ""),
    ] {
        assert_eq!(
            const_answer,
            is_within_reserved_namespace(candidate),
            "{candidate:?} must be classified the same while a const is evaluated as it is at \
             run time"
        );
    }
}

// Paths inside the namespace are refused by the constructor user code reaches

#[test]
#[should_panic(expected = "reserved namespace")]
fn new_refuses_the_reserved_root_itself() {
    let _ = EventType::new("nitinol");
}

#[test]
#[should_panic(expected = "reserved namespace")]
fn new_refuses_a_type_directly_beneath_the_reserved_root() {
    let _ = EventType::new("nitinol.Outbox");
}

#[test]
#[should_panic(expected = "reserved namespace")]
fn new_refuses_a_type_of_a_family_inside_the_reserved_namespace() {
    let _ = EventType::new("nitinol.saga.Outbox");
}

/// The refusal must not spill over onto paths whose first segment merely shares
/// a prefix with the reserved root, nor onto paths that hold `nitinol` below
/// their first segment, nor onto ordinary ones.
#[test]
fn new_accepts_every_path_outside_the_reserved_namespace() {
    for candidate in [
        "nitinolx.Opened",
        "nitinol-1.Opened",
        "nitinol_saga.Opened",
        "my.nitinol.Opened",
        "shop.nitinol",
        "Opened",
    ] {
        assert_eq!(
            EventType::new(candidate).as_str(),
            candidate,
            "EventType::new must accept {candidate:?} unchanged"
        );
    }
}

// The runtime entrances check the shape alone

/// Given a reserved path, When it is read at the store boundary or through the
/// runtime view entrance, Then it is accepted — the same path `new` refuses.
#[test]
fn the_runtime_entrances_accept_the_reserved_paths_new_refuses() {
    for reserved in ["nitinol", "nitinol.Outbox", "nitinol.saga.Outbox"] {
        let owned: MaterializedPath = reserved.parse().unwrap_or_else(|refused| {
            panic!("a row may carry the reserved path {reserved:?}: {refused}")
        });
        let view = EventType::try_from_str(reserved).unwrap_or_else(|refused| {
            panic!("the runtime entrance accepts the reserved path {reserved:?}: {refused}")
        });

        assert_eq!(owned.as_str(), reserved);
        assert_eq!(view.as_str(), reserved);
        assert!(
            std::panic::catch_unwind(|| EventType::new(reserved)).is_err(),
            "{reserved:?} is accepted at run time and refused on the declaring entrance"
        );
    }
}

// The framework's own way in. It is `__private` because it is not a user
// surface: it exists so the records nitinol writes can carry the names nitinol
// reserved, and for nothing else.

const FRAMEWORK_MARKER: &EventType = reserved_event_type("nitinol.saga.outbox");
const PROTOBUF: MediaType = MediaType::new("application/protobuf");
const OCTETS: MediaType = MediaType::new("application/octet-stream");

static FRAMEWORK_ENTRY: EventRegistryEntry = reserved_event_registry_entry(
    "reserved_namespace::OutboxEvent",
    DeclarationKind::Event,
    FRAMEWORK_MARKER,
    1,
    PROTOBUF,
);

#[test]
fn the_framework_constructor_admits_a_reserved_path() {
    assert_eq!(
        FRAMEWORK_MARKER.as_str(),
        "nitinol.saga.outbox",
        "the reserved constructor carries the path through unchanged — it is the one way a \
         framework record gets the path the user constructor refuses"
    );
    assert_eq!(FRAMEWORK_MARKER.family().as_str(), "nitinol.saga");
    assert_eq!(FRAMEWORK_MARKER.type_name().as_str(), "outbox");
    assert!(
        is_within_reserved_namespace(FRAMEWORK_MARKER.as_str()),
        "the path it admitted is inside the namespace, which is the whole reason it exists"
    );
}

/// Given a reserved path built by the framework's constructor and the same text
/// read back from a row, When compared, Then they are equal — a framework
/// record is matched to its marker by equality like any other.
#[test]
fn a_framework_marker_equals_the_row_that_carries_it() {
    let row: MaterializedPath = "nitinol.saga.outbox"
        .parse()
        .expect("a row may carry a reserved path");

    assert!(row == FRAMEWORK_MARKER);
}

#[test]
fn the_framework_constructor_still_enforces_the_shape_of_a_path() {
    // The reserved constructor waives the namespace check and nothing else: a
    // malformed path is malformed whoever declares it.
    for malformed in ["nitinol..saga", "nitinol.saga.", ".nitinol", ""] {
        let refused = std::panic::catch_unwind(|| reserved_event_type(malformed));
        assert!(
            refused.is_err(),
            "{malformed:?} has an empty segment or none, and is refused on every constructor, \
             framework-owned included"
        );
    }
}

#[test]
fn the_framework_constructor_still_enforces_the_segment_alphabet() {
    // The segment alphabet is part of the shape, so the reserved constructor
    // waives it no more than it waives the empty-segment rule.
    for malformed in ["nitinol.saga\n", "nitinol.sa ga", "nitinol.1saga"] {
        let refused = std::panic::catch_unwind(|| reserved_event_type(malformed));
        assert!(
            refused.is_err(),
            "{malformed:?} is outside the segment alphabet, and is refused on every \
             constructor, framework-owned included"
        );
    }
}

// An entry claiming a reserved path is refused the same way, because a
// declaration reaches the column through its entry as much as through its
// `EVENT_TYPE` — whichever kind of declaration it is.

const OPENED: &EventType = EventType::new("shop.order.Opened");

#[test]
#[should_panic(expected = "reserved namespace")]
fn an_event_entry_refuses_a_reserved_path() {
    let _ = EventRegistryEntry::event("reserved_namespace::Impostor", FRAMEWORK_MARKER, 1, OCTETS);
}

#[test]
#[should_panic(expected = "reserved namespace")]
fn a_snapshot_entry_refuses_a_reserved_path() {
    let _ =
        EventRegistryEntry::snapshot("reserved_namespace::Impostor", FRAMEWORK_MARKER, 1, OCTETS);
}

/// Given an entry claiming a path outside the namespace, When it is built, Then
/// it is accepted and tells the machinery exactly what it was declared with.
#[test]
fn an_event_entry_accepts_a_path_outside_the_namespace() {
    let entry = EventRegistryEntry::event("reserved_namespace::Opened", OPENED, 1, OCTETS);

    assert_eq!(entry.declared_by(), "reserved_namespace::Opened");
    assert_eq!(entry.path(), OPENED);
}

/// Given the framework's entry constructor and a reserved path, When the entry
/// is built, Then it is admitted and carries what it was declared with — the
/// counterpart of `reserved_event_type` on the entry side.
#[test]
fn the_framework_entry_constructor_admits_a_reserved_path() {
    assert_eq!(
        FRAMEWORK_ENTRY.declared_by(),
        "reserved_namespace::OutboxEvent"
    );
    assert_eq!(FRAMEWORK_ENTRY.kind(), DeclarationKind::Event);
    assert_eq!(FRAMEWORK_ENTRY.path(), FRAMEWORK_MARKER);
    assert_eq!(FRAMEWORK_ENTRY.revision(), 1);
    assert_eq!(FRAMEWORK_ENTRY.content_type(), PROTOBUF);
}

/// Given the framework's entry constructor, When it is asked for a snapshot
/// declaration at a raised revision, Then the entry carries that kind and that
/// revision — the constructor passes every value through, not only the path.
#[test]
fn the_framework_entry_constructor_carries_the_kind_and_revision_it_was_given() {
    let entry = reserved_event_registry_entry(
        "reserved_namespace::OutboxState",
        DeclarationKind::Snapshot,
        FRAMEWORK_MARKER,
        4,
        OCTETS,
    );

    assert_eq!(entry.kind(), DeclarationKind::Snapshot);
    assert_eq!(entry.revision(), 4);
    assert_eq!(entry.content_type(), OCTETS);
}

/// The framework's constructor waives the namespace rule and nothing else: a
/// revision is numbered from 1 whoever declares it.
#[test]
#[should_panic]
fn the_framework_entry_constructor_still_refuses_revision_zero() {
    let _ = reserved_event_registry_entry(
        "reserved_namespace::OutboxEvent",
        DeclarationKind::Event,
        FRAMEWORK_MARKER,
        0,
        PROTOBUF,
    );
}
