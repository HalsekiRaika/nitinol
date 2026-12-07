//! What an `EventRegistry` answers for, and what it refuses to be built from.
//!
//! ```gherkin
//!   Scenario: a declaration is looked up by its kind and the path it claims
//!     Given one entry per declaring type, of every shape an event type has
//!     When a registry is built from them
//!     Then each is found under its kind and its canonical path
//!     And it is not found under the other kind
//!
//!   Scenario: a path no entry claimed
//!     Then the lookup finds nothing
//!
//!   Scenario: an event and a snapshot written down as one path
//!     Given an event entry and a snapshot entry claiming the same path
//!     When a registry is built from both
//!     Then the build succeeds, each is found under its own kind, and the
//!          enumeration lists both
//!
//!   Scenario: a canonical path two declarations of one kind both claim
//!     Given two types declaring one family and one type name between them
//!     When a registry is built from both
//!     Then the build fails, naming the path and every declaration that claimed
//!          it — for events and for snapshots alike
//!
//!   Scenario: one declaration reaching the registry twice
//!     Then the build fails the same way
//!
//!   Scenario: a struct and an enum a shorter family would once have collided
//!     Then both are found — the grammar leaves them no path to share
//! ```
//!
//! These clauses judge the validation a registry is built through, which is
//! the whole of what the process-wide registry adds to the entries the linker
//! collected. Nothing here reaches the linker: entries are handed over by hand
//! so a clause about a collision can live beside a clause that requires none,
//! which entries placed in the process-wide slice could not.
//!
//! Handing entries over is what `__private::event_registry_from_entries` is
//! for, and it is `__private` because it is not a user surface: the validation
//! it runs is the framework's defence layer, reachable here so the layer can be
//! judged on its own and reachable by a conformance suite for the same reason.
//!
//! A declaration is written down as one canonical path, so an entry carries one
//! path; the registry keys it by that path together with its kind.

use std::collections::BTreeSet;

use nitinol_persistence::__private::event_registry_from_entries;
use nitinol_persistence::{
    DeclarationKind, EventRegistry, EventRegistryEntry, EventType, MaterializedPath, MediaType,
};

/// The format these hand-placed entries name; nothing here encodes a payload.
const OCTETS: MediaType = MediaType::new("application/octet-stream");

// Every shape an event type has: no family, a deep family, a one-segment family.

const BARE: &EventType = EventType::new("Bare");
const NESTED: &EventType = EventType::new("persistence.registry.deep.Nested");
const CHOICE: &EventType = EventType::new("persistence.registry.Choice");

const BARE_DECLARER: &str = "event_registry::Bare";
const NESTED_DECLARER: &str = "event_registry::Nested";
const CHOICE_DECLARER: &str = "event_registry::Choice";

static BARE_ENTRY: EventRegistryEntry = EventRegistryEntry::event(BARE_DECLARER, BARE, 1, OCTETS);
static NESTED_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event(NESTED_DECLARER, NESTED, 1, OCTETS);
static CHOICE_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event(CHOICE_DECLARER, CHOICE, 1, OCTETS);

fn shapes() -> Result<EventRegistry, nitinol_persistence::EventRegistryError> {
    event_registry_from_entries([&BARE_ENTRY, &NESTED_ENTRY, &CHOICE_ENTRY])
}

fn path(text: &str) -> MaterializedPath {
    text.parse()
        .expect("a fixture path parses as a materialized path")
}

/// Which declaration a lookup found, by the name it was declared under.
///
/// `at` is a view, so a lookup is made with a declaration as it is and with a
/// row read back through `&*row` (or deref coercion), with no key built.
fn found(registry: &EventRegistry, kind: DeclarationKind, at: &EventType) -> Option<&'static str> {
    registry
        .lookup(kind, at)
        .map(EventRegistryEntry::declared_by)
}

#[test]
fn every_shape_of_event_type_is_found_under_its_kind_and_the_path_it_is_stored_under() {
    let registry = shapes().expect("entries claiming distinct canonical paths build a registry");

    assert_eq!(
        found(&registry, DeclarationKind::Event, &path("Bare")),
        Some(BARE_DECLARER),
        "an event type with no family is written down as its type name alone"
    );
    assert_eq!(
        found(
            &registry,
            DeclarationKind::Event,
            &path("persistence.registry.deep.Nested")
        ),
        Some(NESTED_DECLARER),
        "an event type with a family is written down as family and type name"
    );
    assert_eq!(
        found(
            &registry,
            DeclarationKind::Event,
            &path("persistence.registry.Choice")
        ),
        Some(CHOICE_DECLARER),
        "a declaration is written down as one path: its family and its type name"
    );
}

#[test]
fn the_entry_found_is_the_one_that_was_handed_over() {
    let registry = shapes().expect("entries claiming distinct canonical paths build a registry");

    let entry = registry
        .lookup(DeclarationKind::Event, NESTED)
        .expect("a declared event is found under its kind and path");

    assert!(
        std::ptr::eq(entry, &NESTED_ENTRY),
        "the registry hands out the collected entry itself, not a copy rebuilt from its path"
    );
    assert_eq!(entry.kind(), DeclarationKind::Event);
    assert_eq!(entry.path(), NESTED);
}

/// Given a registry, When it is looked up with a declaration (`&'static
/// EventType`) and with the view of a row read back from a store, Then both
/// find the same collected entry — the two sides of the column meet in one
/// lookup.
#[test]
fn a_declaration_and_a_row_find_the_same_entry() {
    let registry = shapes().expect("entries claiming distinct canonical paths build a registry");
    let row = path("persistence.registry.deep.Nested");

    let by_declaration = registry
        .lookup(DeclarationKind::Event, NESTED)
        .expect("found with the declaration");
    let by_row = registry
        .lookup(DeclarationKind::Event, &row)
        .expect("found with the row read back from a store");

    assert!(std::ptr::eq(by_declaration, &NESTED_ENTRY));
    assert!(std::ptr::eq(by_row, &NESTED_ENTRY));
}

#[test]
fn a_path_no_entry_claimed_is_found_under_neither_kind() {
    let registry = shapes().expect("entries claiming distinct canonical paths build a registry");

    for kind in [DeclarationKind::Event, DeclarationKind::Snapshot] {
        assert_eq!(
            found(
                &registry,
                kind,
                &path("persistence.registry.deep.Unregistered")
            ),
            None,
            "a registry answers for the declarations its entries made and no others ({kind:?})"
        );
        assert_eq!(
            found(
                &registry,
                kind,
                &path("persistence.registry.deep.Nested.Raised")
            ),
            None,
            "a declaration answers for its own path and for no path beneath it ({kind:?})"
        );
    }
}

#[test]
fn an_event_is_not_found_under_the_snapshot_kind() {
    let registry = shapes().expect("entries claiming distinct canonical paths build a registry");

    assert_eq!(
        found(&registry, DeclarationKind::Snapshot, NESTED),
        None,
        "the kind is part of the key: an event's path names no snapshot"
    );
}

#[test]
fn the_registry_enumerates_every_declaration_it_was_built_from() {
    let registry = shapes().expect("entries claiming distinct canonical paths build a registry");

    assert_eq!(registry.len(), 3, "one declaration per entry handed over");
    assert!(!registry.is_empty());

    let listed: BTreeSet<&'static str> = registry
        .declarations()
        .map(EventRegistryEntry::declared_by)
        .collect();
    assert_eq!(
        listed,
        BTreeSet::from([BARE_DECLARER, NESTED_DECLARER, CHOICE_DECLARER]),
        "the enumeration lists each declaration once, and nothing it was not built from"
    );
}

#[test]
fn a_registry_built_from_no_entries_is_empty() {
    let registry = event_registry_from_entries(std::iter::empty::<&'static EventRegistryEntry>())
        .expect("no entries is no collision");

    assert!(registry.is_empty());
    assert_eq!(registry.len(), 0);
    assert_eq!(registry.declarations().count(), 0);
}

// An event and a snapshot written down as one path. Their link-time symbols
// already carry different prefixes, so the two are declared side by side; the
// registry keys a declaration by its kind as well as its path, so neither
// shadows the other.

const SHARED: &EventType = EventType::new("persistence.registry.Cart");
const SHARED_EVENT_DECLARER: &str = "event_registry::shared::CartEvent";
const SHARED_SNAPSHOT_DECLARER: &str = "event_registry::shared::CartSnapshot";

static SHARED_EVENT: EventRegistryEntry =
    EventRegistryEntry::event(SHARED_EVENT_DECLARER, SHARED, 1, OCTETS);
static SHARED_SNAPSHOT: EventRegistryEntry =
    EventRegistryEntry::snapshot(SHARED_SNAPSHOT_DECLARER, SHARED, 1, OCTETS);

#[test]
fn an_event_and_a_snapshot_claiming_one_path_build_a_registry_together() {
    let registry = event_registry_from_entries([&SHARED_EVENT, &SHARED_SNAPSHOT]).expect(
        "an event and a snapshot sharing a path are two declarations of different kinds, not a \
         collision",
    );

    assert_eq!(
        found(&registry, DeclarationKind::Event, SHARED),
        Some(SHARED_EVENT_DECLARER),
        "the event is found under the event kind"
    );
    assert_eq!(
        found(&registry, DeclarationKind::Snapshot, SHARED),
        Some(SHARED_SNAPSHOT_DECLARER),
        "the snapshot is found under the snapshot kind, not shadowed by the event"
    );
    assert_eq!(
        registry.len(),
        2,
        "both declarations are kept: one per kind"
    );

    let listed: BTreeSet<(&'static str, bool)> = registry
        .declarations()
        .map(|entry| {
            (
                entry.declared_by(),
                entry.kind() == DeclarationKind::Snapshot,
            )
        })
        .collect();
    assert_eq!(
        listed,
        BTreeSet::from([
            (SHARED_EVENT_DECLARER, false),
            (SHARED_SNAPSHOT_DECLARER, true),
        ]),
        "the enumeration lists the declarations of both kinds"
    );
}

#[test]
fn the_kinds_sharing_a_path_do_not_depend_on_the_order_the_entries_arrived_in() {
    let registry = event_registry_from_entries([&SHARED_SNAPSHOT, &SHARED_EVENT])
        .expect("an event and a snapshot sharing a path build a registry in either order");

    assert_eq!(
        found(&registry, DeclarationKind::Event, SHARED),
        Some(SHARED_EVENT_DECLARER)
    );
    assert_eq!(
        found(&registry, DeclarationKind::Snapshot, SHARED),
        Some(SHARED_SNAPSHOT_DECLARER)
    );
}

// The collision a shorter family used to make possible. A type name is one
// segment, so `a.b.C` is read as family `a.b` and type name `C` and as nothing
// else: a type `b` of family `a` is written down as `a.b`, a path of its own.

const STRUCT_C_OF_A_B: &EventType = EventType::new("a.b.C");
const TYPE_B_OF_A: &EventType = EventType::new("a.b");

const STRUCT_C_DECLARER: &str = "event_registry::grammar::C";
const TYPE_B_DECLARER: &str = "event_registry::grammar::B";

static STRUCT_C_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event(STRUCT_C_DECLARER, STRUCT_C_OF_A_B, 1, OCTETS);
static TYPE_B_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event(TYPE_B_DECLARER, TYPE_B_OF_A, 1, OCTETS);

#[test]
fn a_deeper_family_and_a_shorter_one_claim_paths_of_their_own() {
    assert_ne!(
        STRUCT_C_OF_A_B, TYPE_B_OF_A,
        "a type name is one segment, so the two declarations decompose differently and cannot \
         share a path"
    );

    let registry = event_registry_from_entries([&STRUCT_C_ENTRY, &TYPE_B_ENTRY])
        .expect("declarations the grammar keeps apart build a registry together");

    assert_eq!(
        found(&registry, DeclarationKind::Event, &path("a.b.C")),
        Some(STRUCT_C_DECLARER)
    );
    assert_eq!(
        found(&registry, DeclarationKind::Event, &path("a.b")),
        Some(TYPE_B_DECLARER)
    );
}

// The collision that remains: two types of one kind declaring one family and
// one type name between them. A row carrying the path names either of them, so
// the build is refused instead.

const CONTESTED: &EventType = EventType::new("a.b.Contested");

const FIRST_DECLARER: &str = "event_registry::collision::First";
const SECOND_DECLARER: &str = "event_registry::collision::Second";

static FIRST_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event(FIRST_DECLARER, CONTESTED, 1, OCTETS);
static SECOND_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event(SECOND_DECLARER, CONTESTED, 1, OCTETS);

#[test]
fn a_canonical_path_two_declarations_claim_fails_the_build_and_names_both() {
    let Err(refusal) = event_registry_from_entries([&FIRST_ENTRY, &SECOND_ENTRY]) else {
        panic!(
            "one canonical path cannot answer for two event types, and the build was accepted — \
             a lookup of the path would have found whichever the linker placed last"
        )
    };

    let reported = refusal.to_string();
    assert!(
        reported.contains("a.b.Contested"),
        "the refusal names the canonical path that was claimed twice, and it reported {reported:?}"
    );
    assert!(
        reported.contains(FIRST_DECLARER) && reported.contains(SECOND_DECLARER),
        "the refusal names every declaration that claimed the path — a caller cannot find the two \
         definitions to rename without them — and it reported {reported:?}"
    );
}

const CONTESTED_SNAPSHOT: &EventType = EventType::new("a.b.ContestedSnapshot");

const FIRST_SNAPSHOT_DECLARER: &str = "event_registry::collision::FirstSnapshot";
const SECOND_SNAPSHOT_DECLARER: &str = "event_registry::collision::SecondSnapshot";

static FIRST_SNAPSHOT_ENTRY: EventRegistryEntry =
    EventRegistryEntry::snapshot(FIRST_SNAPSHOT_DECLARER, CONTESTED_SNAPSHOT, 1, OCTETS);
static SECOND_SNAPSHOT_ENTRY: EventRegistryEntry =
    EventRegistryEntry::snapshot(SECOND_SNAPSHOT_DECLARER, CONTESTED_SNAPSHOT, 1, OCTETS);

#[test]
fn a_path_two_snapshots_claim_fails_the_build_as_two_events_do() {
    let Err(refusal) = event_registry_from_entries([&FIRST_SNAPSHOT_ENTRY, &SECOND_SNAPSHOT_ENTRY])
    else {
        panic!(
            "one path cannot answer for two snapshot types, and the build was accepted — the kind \
             keeps an event and a snapshot apart, not two declarations of the same kind"
        )
    };

    let reported = refusal.to_string();
    assert!(
        reported.contains("a.b.ContestedSnapshot"),
        "the refusal names the path the snapshots collided on, and it reported {reported:?}"
    );
    assert!(
        reported.contains(FIRST_SNAPSHOT_DECLARER) && reported.contains(SECOND_SNAPSHOT_DECLARER),
        "the refusal names both snapshot declarations, and it reported {reported:?}"
    );
}

#[test]
fn the_refusal_does_not_depend_on_the_order_the_entries_arrived_in() {
    let forwards = event_registry_from_entries([&FIRST_ENTRY, &SECOND_ENTRY])
        .expect_err("a canonical path claimed twice fails the build")
        .to_string();
    let backwards = event_registry_from_entries([&SECOND_ENTRY, &FIRST_ENTRY])
        .expect_err("a canonical path claimed twice fails the build")
        .to_string();

    assert_eq!(
        forwards, backwards,
        "the order entries reach the registry in is the linker's, which nothing in the source \
         fixes: a refusal that reads differently from one build to the next names a different \
         definition to go and fix each time"
    );
}

#[test]
fn a_refusal_over_both_kinds_does_not_depend_on_the_order_the_entries_arrived_in() {
    let forwards = event_registry_from_entries([
        &FIRST_ENTRY,
        &SECOND_ENTRY,
        &FIRST_SNAPSHOT_ENTRY,
        &SECOND_SNAPSHOT_ENTRY,
    ])
    .expect_err("two contested paths fail the build")
    .to_string();
    let backwards = event_registry_from_entries([
        &SECOND_SNAPSHOT_ENTRY,
        &SECOND_ENTRY,
        &FIRST_SNAPSHOT_ENTRY,
        &FIRST_ENTRY,
    ])
    .expect_err("two contested paths fail the build")
    .to_string();

    assert_eq!(
        forwards, backwards,
        "collisions of both kinds are reported in an order fixed by kind and path, not by the \
         linker's placement"
    );
}

// Two contested paths at once. A refusal that stops at the first sends a caller
// back for a second build to be told about the second.

const FIRST_SHARED: &EventType = EventType::new("shared.First");
const SECOND_SHARED: &EventType = EventType::new("shared.Second");

static LEFT_FIRST: EventRegistryEntry =
    EventRegistryEntry::event("event_registry::pair::LeftFirst", FIRST_SHARED, 1, OCTETS);
static RIGHT_FIRST: EventRegistryEntry =
    EventRegistryEntry::event("event_registry::pair::RightFirst", FIRST_SHARED, 1, OCTETS);
static LEFT_SECOND: EventRegistryEntry =
    EventRegistryEntry::event("event_registry::pair::LeftSecond", SECOND_SHARED, 1, OCTETS);
static RIGHT_SECOND: EventRegistryEntry = EventRegistryEntry::event(
    "event_registry::pair::RightSecond",
    SECOND_SHARED,
    1,
    OCTETS,
);

#[test]
fn every_path_more_than_one_declaration_claims_is_named_not_only_the_first() {
    let Err(refusal) =
        event_registry_from_entries([&LEFT_FIRST, &RIGHT_FIRST, &LEFT_SECOND, &RIGHT_SECOND])
    else {
        panic!("two contested paths cannot both be served")
    };

    let reported = refusal.to_string();
    assert!(
        reported.contains("shared.First") && reported.contains("shared.Second"),
        "a build fails once and reports every path it could not serve, so a caller fixes them in \
         one pass rather than one build per collision; it reported {reported:?}"
    );
}

// The same declaration reaching the registry twice — what a crate linked at two
// versions puts in the slice. Serving it would leave the registry's answer
// depending on which copy the linker happened to place last.

const TWICE: &EventType = EventType::new("persistence.registry.Twice");
const TWICE_DECLARER: &str = "event_registry::duplicate::Twice";

static FIRST_LINK: EventRegistryEntry = EventRegistryEntry::event(TWICE_DECLARER, TWICE, 1, OCTETS);
static SECOND_LINK: EventRegistryEntry =
    EventRegistryEntry::event(TWICE_DECLARER, TWICE, 1, OCTETS);

#[test]
fn one_declaration_reaching_the_registry_twice_fails_the_build() {
    let Err(refusal) = event_registry_from_entries([&FIRST_LINK, &SECOND_LINK]) else {
        panic!(
            "a declaration collected twice is a duplicate registration, and the build was accepted"
        )
    };

    let reported = refusal.to_string();
    assert!(
        reported.contains("persistence.registry.Twice"),
        "the refusal names the canonical path that was registered twice, and it reported \
         {reported:?}"
    );
    assert!(
        reported.contains(TWICE_DECLARER),
        "the refusal names the declaration behind the duplicate, and it reported {reported:?}"
    );
}
