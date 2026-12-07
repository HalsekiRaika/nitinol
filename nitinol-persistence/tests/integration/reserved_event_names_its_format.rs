//! What `reserved_event!` places in the registry for a framework-owned record:
//! one entry of kind `Event`, carrying the content type the invocation states
//! and the revision it states — 1 when it states none.
//!
//! ```gherkin
//!   Scenario: a record that states no revision
//!     Given a `reserved_event!` naming a content type and no revision
//!     When the entry it placed is read back from the slice
//!     Then it is an `Event` entry at revision 1 carrying that content type
//!
//!   Scenario: a record at a raised revision
//!     Given a `reserved_event!` naming a content type and `revision = 2`
//!     Then its entry carries revision 2 and that content type
//!
//!   Scenario: the record's rows name the same values
//!     Given a `reserved_event!` invocation
//!     Then the `CONTENT_TYPE` and `REVISION` constants it places in its module
//!          are the content type and revision its entry carries
//! ```
//!
//! Each invocation sits in a module of its own, as the macro requires.

use nitinol_persistence::{
    linked_registry, DeclarationKind, EventRegistryEntry, EventType, MediaType, EVENT_REGISTRY,
};

mod unrevised {
    nitinol_persistence::reserved_event! {
        pub const UNREVISED {
            family = "nitinol.persistence_test",
            type_name = "unrevised",
            declared_by = UnrevisedRecord,
            content_type = "application/protobuf",
        }
    }
}

mod revised {
    nitinol_persistence::reserved_event! {
        pub const REVISED {
            family = "nitinol.persistence_test",
            type_name = "revised",
            declared_by = RevisedRecord,
            content_type = "application/octet-stream",
            revision = 2,
        }
    }
}

/// The one entry this binary linked for `path`.
fn entry_for(path: &'static EventType) -> &'static EventRegistryEntry {
    let linked: &'static [EventRegistryEntry] = &EVENT_REGISTRY;
    let mut found = linked.iter().filter(|entry| entry.path() == path);
    let entry = found
        .next()
        .unwrap_or_else(|| panic!("`reserved_event!` places an entry for `{path}`"));
    assert!(
        found.next().is_none(),
        "one invocation places one entry, and `{path}` has more than one"
    );
    entry
}

#[test]
fn a_reserved_record_that_states_no_revision_is_at_revision_one() {
    let entry = entry_for(unrevised::UNREVISED);

    assert_eq!(entry.kind(), DeclarationKind::Event);
    assert_eq!(entry.revision(), 1);
    assert_eq!(entry.content_type(), MediaType::new("application/protobuf"));
    assert!(
        entry.declared_by().ends_with("::UnrevisedRecord"),
        "the entry names the declaring type, and it named {:?}",
        entry.declared_by()
    );
}

#[test]
fn a_reserved_record_carries_the_revision_and_content_type_it_states() {
    let entry = entry_for(revised::REVISED);

    assert_eq!(entry.kind(), DeclarationKind::Event);
    assert_eq!(entry.revision(), 2);
    assert_eq!(
        entry.content_type(),
        MediaType::new("application/octet-stream")
    );
}

/// The content type and revision an invocation states are written once and
/// reach two places: the registry entry, and the constants the record's
/// `SystemEvent` implementation names for the rows it writes. Both are read
/// here, so the two cannot drift apart.
#[test]
fn the_constants_a_reserved_record_names_its_rows_with_are_the_ones_its_entry_carries() {
    for (path, content_type, revision) in [
        (
            unrevised::UNREVISED,
            unrevised::CONTENT_TYPE,
            unrevised::REVISION,
        ),
        (revised::REVISED, revised::CONTENT_TYPE, revised::REVISION),
    ] {
        let entry = entry_for(path);

        assert_eq!(
            (content_type, revision),
            (entry.content_type(), entry.revision()),
            "`{path}`'s constants state the content type and revision its entry carries"
        );
    }
    assert_eq!(
        (revised::CONTENT_TYPE, revised::REVISION),
        (MediaType::new("application/octet-stream"), 2),
        "the constants are the values the invocation states"
    );
    assert_eq!(
        (unrevised::CONTENT_TYPE, unrevised::REVISION),
        (MediaType::new("application/protobuf"), 1),
        "an invocation that states no revision names revision 1"
    );
}

#[test]
fn a_reserved_record_is_found_under_its_kind_and_path_like_any_other() {
    let registry = linked_registry()
        .expect("a binary whose entries claim distinct canonical paths builds its registry");

    let found = registry
        .lookup(
            DeclarationKind::Event,
            &"nitinol.persistence_test.revised"
                .parse::<nitinol_persistence::MaterializedPath>()
                .expect("a reserved record's path parses as a materialized path"),
        )
        .map(EventRegistryEntry::path);
    assert_eq!(found, Some(revised::REVISED));
}
