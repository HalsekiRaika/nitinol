//! What the linker collects, without anyone registering anything by hand.
//!
//! ```gherkin
//!   Scenario: an entry placed in the slice is collected
//!     Given entries declared in a crate this binary links
//!     When a registry is built from what was linked
//!     Then every one of them is found under its kind and the canonical path
//!          it declared, and the enumeration lists it
//!
//!   Scenario: a path no linked entry declares
//!     Then the lookup finds nothing — collection is what the linker found, not
//!          everything that could exist
//!
//!   Scenario: the registry a process shares
//!     Given the registry has already been handed out once
//!     When it is asked for again
//!     Then the same one is handed out — it is built once for the process, and
//!          no caller builds one of its own
//! ```
//!
//! The entries below stand for what `#[derive(Event)]` writes: one entry per
//! declaring type, carrying the one canonical path that type is written down
//! as. A hand-written `impl Event` places the same shape itself, which is why
//! the entry type and the slice are public rather than hidden behind the derive.
//!
//! `linked_registry` is public: it enumerates the declarations this binary
//! linked, in place of reflection, and looks one up by kind and path. There is
//! still no constructor for a caller to call — or to forget to call.

use linkme::distributed_slice;
use nitinol_persistence::{
    linked_registry, DeclarationKind, EventRegistryEntry, EventType, Family, MaterializedPath,
    MediaType, TypeName, EVENT_REGISTRY,
};

/// The format these hand-placed entries name; nothing here encodes a payload.
const OCTETS: MediaType = MediaType::new("application/octet-stream");

const MARKER: EventType =
    EventType::new(Family::new("persistence.linked"), TypeName::new("Marker"));
const SOLO: EventType = EventType::new(Family::new(""), TypeName::new("Solo"));

#[distributed_slice(EVENT_REGISTRY)]
static MARKER_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event("event_registry_linked::Marker", MARKER, 1, OCTETS);

#[distributed_slice(EVENT_REGISTRY)]
static SOLO_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event("event_registry_linked::Solo", SOLO, 1, OCTETS);

fn path(text: &str) -> MaterializedPath {
    text.parse()
        .expect("a fixture path parses as a materialized path")
}

/// Which declaration a lookup of the linked registry found, by the name it was
/// declared under.
fn found(kind: DeclarationKind, at: &str) -> Option<&'static str> {
    linked_registry()
        .expect("a binary whose entries claim distinct canonical paths builds its registry")
        .lookup(kind, &path(at))
        .map(EventRegistryEntry::declared_by)
}

#[test]
fn an_entry_placed_in_the_slice_is_collected_with_no_registration_by_hand() {
    assert_eq!(
        found(DeclarationKind::Event, "persistence.linked.Marker"),
        Some("event_registry_linked::Marker"),
        "a declaration is collected under its kind and the one canonical path it is written down \
         as"
    );
    assert_eq!(
        found(DeclarationKind::Event, "Solo"),
        Some("event_registry_linked::Solo"),
        "a second declaration is collected alongside the first, not instead of it"
    );
}

#[test]
fn the_linked_registry_enumerates_what_was_placed_in_the_slice() {
    let registry = linked_registry()
        .expect("a binary whose entries claim distinct canonical paths builds its registry");

    let listed: Vec<&'static str> = registry
        .declarations()
        .map(EventRegistryEntry::declared_by)
        .collect();
    for declared_by in [
        "event_registry_linked::Marker",
        "event_registry_linked::Solo",
    ] {
        assert!(
            listed.contains(&declared_by),
            "the enumeration lists every declaration the binary linked, and {declared_by:?} is \
             missing from {listed:?}"
        );
    }
    assert_eq!(
        registry.len(),
        listed.len(),
        "the count is the number of declarations the enumeration lists"
    );
}

#[test]
fn a_path_no_linked_entry_declares_is_found_under_neither_kind() {
    for kind in [DeclarationKind::Event, DeclarationKind::Snapshot] {
        assert_eq!(
            found(kind, "persistence.linked.Absent"),
            None,
            "collection reaches what the linker found and nothing else ({kind:?})"
        );
        assert_eq!(
            found(kind, "persistence.linked.Marker.Raised"),
            None,
            "a declaration answers for its own path and for no path beneath it ({kind:?})"
        );
    }
    assert_eq!(
        found(DeclarationKind::Snapshot, "persistence.linked.Marker"),
        None,
        "an event declaration is not found under the snapshot kind"
    );
}

#[test]
fn the_registry_handed_out_is_the_one_the_process_already_built() {
    let first = linked_registry().expect("a binary whose entries claim distinct paths builds one");
    let second = linked_registry().expect("a binary whose entries claim distinct paths builds one");

    assert!(
        std::ptr::eq(first, second),
        "the registry is built once for the process and handed out again: a caller that got a \
         registry of its own would be paying to read the slice for every store it opens, and two \
         registries of one binary could not disagree about anything except by one of them being \
         stale"
    );
}
