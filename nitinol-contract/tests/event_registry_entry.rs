//! A registry entry is one declaration: what declared it, which kind of
//! declaration it is, the one path it is written down under, the revision of
//! its wire shape, and the content type its format names.
//!
//! The machinery reads an entry back through its accessors and nothing else,
//! so each clause below builds an entry and reads every value back: an entry
//! that dropped, defaulted or swapped one of them would leave the machinery
//! answering for a declaration that was never made.
//!
//! The entries below that are `static` are built while the static is
//! evaluated, so this file stops compiling if a constructor stops being a
//! `const fn`. The refusals are observed by calling the same constructors at
//! run time, where a refusal is a panic; their compile-time form is the crate's
//! `compile_fail` doctests.
//!
//! The reserved-namespace refusal is pinned with the rest of that law in
//! `reserved_namespace.rs`.

use nitinol_contract::{
    DeclarationKind, EventRegistryEntry, EventType, Family, MediaType, TypeName,
};

const OPENED: EventType = EventType::new(Family::new("shop.order"), TypeName::new("Opened"));
const ORDER_STATE: EventType = EventType::new(
    Family::new("shop.order.snapshot"),
    TypeName::new("OrderState"),
);
const JSON: MediaType = MediaType::new("application/json");
const OCTETS: MediaType = MediaType::new("application/octet-stream");

static OPENED_ENTRY: EventRegistryEntry =
    EventRegistryEntry::event("event_registry_entry::Opened", OPENED, 1, JSON);

static ORDER_STATE_ENTRY: EventRegistryEntry =
    EventRegistryEntry::snapshot("event_registry_entry::OrderState", ORDER_STATE, 3, OCTETS);

/// Given an event entry built in a `static`, When it is read back, Then every
/// value it was built with comes back, and its kind is `Event`.
#[test]
fn an_event_entry_reads_back_what_it_was_declared_with() {
    assert_eq!(OPENED_ENTRY.declared_by(), "event_registry_entry::Opened");
    assert_eq!(OPENED_ENTRY.kind(), DeclarationKind::Event);
    assert_eq!(OPENED_ENTRY.path(), OPENED);
    assert_eq!(OPENED_ENTRY.revision(), 1);
    assert_eq!(OPENED_ENTRY.content_type(), JSON);
}

/// Given a snapshot entry built in a `static`, When it is read back, Then every
/// value it was built with comes back, and its kind is `Snapshot`.
#[test]
fn a_snapshot_entry_reads_back_what_it_was_declared_with() {
    assert_eq!(
        ORDER_STATE_ENTRY.declared_by(),
        "event_registry_entry::OrderState"
    );
    assert_eq!(ORDER_STATE_ENTRY.kind(), DeclarationKind::Snapshot);
    assert_eq!(ORDER_STATE_ENTRY.path(), ORDER_STATE);
    assert_eq!(ORDER_STATE_ENTRY.revision(), 3);
    assert_eq!(ORDER_STATE_ENTRY.content_type(), OCTETS);
}

/// Given one path declared once as an event and once as a snapshot, When the
/// two entries are compared, Then they agree on the path and differ on the
/// kind — the kind is carried, not inferred from the path.
#[test]
fn the_kind_is_the_constructor_that_built_the_entry() {
    let as_event = EventRegistryEntry::event("event_registry_entry::Same", OPENED, 2, OCTETS);
    let as_snapshot = EventRegistryEntry::snapshot("event_registry_entry::Same", OPENED, 2, OCTETS);

    assert_eq!(as_event.path(), as_snapshot.path());
    assert_eq!(as_event.kind(), DeclarationKind::Event);
    assert_eq!(as_snapshot.kind(), DeclarationKind::Snapshot);
    assert_ne!(as_event.kind(), as_snapshot.kind());
}

/// Given a raised revision, When an event entry is built with it, Then the
/// entry carries that revision rather than the default one.
#[test]
fn an_event_entry_carries_a_raised_revision() {
    let entry = EventRegistryEntry::event("event_registry_entry::Opened", OPENED, 7, JSON);

    assert_eq!(entry.revision(), 7);
}

/// A revision numbers one declaration's wire shapes from 1; there is no
/// revision 0 for an event.
#[test]
#[should_panic]
fn an_event_entry_refuses_revision_zero() {
    let _ = EventRegistryEntry::event("event_registry_entry::Opened", OPENED, 0, JSON);
}

/// The same numbering holds for a snapshot.
#[test]
#[should_panic]
fn a_snapshot_entry_refuses_revision_zero() {
    let _ =
        EventRegistryEntry::snapshot("event_registry_entry::OrderState", ORDER_STATE, 0, OCTETS);
}
