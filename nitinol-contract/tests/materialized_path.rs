//! Contract tests for the owned [`MaterializedPath`].
//!
//! `EventType` stays a `Copy`, `const`-usable identity built from
//! `&'static str` components. `MaterializedPath` is the owned, parseable
//! projection of that identity: a `.`-delimited segment list that round-trips
//! through its `Display`/`FromStr` (canonical string form) and answers
//! hierarchical, segment-boundary prefix questions via `is_within`.
//!
//! The canonical string of a path must equal the one-way `EventType::Display`
//! rendering (`family.TypeName`, family prefix omitted when empty), so a single
//! wire column can be produced from either side.
//!
//! `is_within` is the descendant rule every `event_type_prefix` search rests on,
//! and it is unchanged: a prefix selects itself and everything beneath it, on
//! segment boundaries. What changed is the projection — a path holds the
//! family's segments and the type name, and nothing after it.

use std::error::Error;

use nitinol_contract::{EventType, Family, MaterializedPath, MaterializedPathParseError, TypeName};

fn path(s: &str) -> MaterializedPath {
    s.parse::<MaterializedPath>()
        .unwrap_or_else(|_| panic!("`{s}` must parse as a MaterializedPath"))
}

// Projection from EventType — to_path() / From<&EventType>

/// Given an EventType with a non-empty family, When projected to a path, Then
/// the canonical string is `family.TypeName` — the projection appends the type
/// name and stops.
#[test]
fn to_path_renders_family_then_type_name_and_nothing_further() {
    let et = EventType::new(
        Family::new("shop.order.outbox"),
        TypeName::new("TellRequested"),
    );
    assert_eq!(et.to_path().to_string(), "shop.order.outbox.TellRequested");
}

/// Given an EventType with an empty family, When projected to a path, Then the
/// family prefix (and its dot) is omitted, matching `EventType::Display`.
#[test]
fn to_path_omits_prefix_for_empty_family() {
    let et = EventType::new(Family::new(""), TypeName::new("Incremented"));
    assert_eq!(et.to_path().to_string(), "Incremented");
}

/// Given the canonical string of any EventType, When compared to that
/// EventType's `Display`, Then the two renderings are identical (the path's
/// canonical form is the single-column projection of the identity).
#[test]
fn path_canonical_string_equals_event_type_display() {
    let cases = [
        EventType::new(Family::new("shop.order.outbox"), TypeName::new("Scheduled")),
        EventType::new(Family::new("saga.upstream"), TypeName::new("OrderEvent")),
        EventType::new(Family::new(""), TypeName::new("Bare")),
    ];
    for et in cases {
        assert_eq!(et.to_path().to_string(), et.to_string());
    }
}

/// Given `From<&EventType>`, When a path is built from an EventType reference,
/// Then it equals the path produced by `to_path` (the two entry points agree).
#[test]
fn from_event_type_reference_matches_to_path() {
    let et = EventType::new(Family::new("saga.upstream"), TypeName::new("OrderEvent"));
    assert_eq!(MaterializedPath::from(&et), et.to_path());
}

// String round-trip — Display / FromStr

/// Given a canonical multi-segment string, When parsed and re-rendered, Then
/// the original string is reproduced exactly (round-trip is loss-free).
#[test]
fn parse_then_display_round_trips_multi_segment_path() {
    let s = "shop.order.outbox.TellRequested";
    assert_eq!(path(s).to_string(), s);
}

/// Given a single-segment string (empty-family event), When parsed and
/// re-rendered, Then the original string is reproduced.
#[test]
fn parse_then_display_round_trips_single_segment_path() {
    let s = "Incremented";
    assert_eq!(path(s).to_string(), s);
}

/// Given a path projected from an EventType, When re-parsed from its canonical
/// string, Then the re-parsed path equals the projected one (Eq round-trip).
#[test]
fn projected_path_round_trips_through_parse() {
    let et = EventType::new(Family::new("saga.upstream"), TypeName::new("OrderEvent"));
    let projected = et.to_path();
    let reparsed = projected
        .to_string()
        .parse::<MaterializedPath>()
        .expect("must re-parse");
    assert_eq!(reparsed, projected);
}

// is_within — hierarchical prefix match on segment boundaries

/// Given a descendant path, When compared against an ancestor prefix, Then it
/// is reported as within that ancestor (deeper segments are allowed).
#[test]
fn is_within_true_for_descendant_on_segment_boundary() {
    let child = path("shop.order.outbox.TellRequested");
    let ancestor = path("shop.order");
    assert!(child.is_within(&ancestor));
}

/// Given a path equal to the prefix, When compared, Then it is reported as
/// within (a path contains itself — exact match is the degenerate prefix).
#[test]
fn is_within_true_for_exact_match() {
    let p = path("saga.upstream.OrderEvent");
    assert!(p.is_within(&p));
}

/// Given a path sharing a raw string prefix but crossing no segment boundary,
/// When compared, Then it is NOT within (`shop.orderx` is not under
/// `shop.order`).
#[test]
fn is_within_false_for_raw_prefix_without_segment_boundary() {
    let sibling = path("shop.orderx.outbox");
    let ancestor = path("shop.order");
    assert!(!sibling.is_within(&ancestor));
}

/// Given two paths that diverge on their final segment, When compared, Then
/// neither is within the other — sibling type names under one family stay
/// distinct.
#[test]
fn is_within_false_when_final_segment_diverges() {
    let cancelled = path("saga.upstream.OrderCancelled");
    let placed = path("saga.upstream.OrderPlaced");
    assert!(!cancelled.is_within(&placed));
}

/// Given an ancestor deeper than the path, When compared, Then the shallower
/// path is NOT within the deeper one (direction matters).
#[test]
fn is_within_false_when_ancestor_is_deeper() {
    let shallow = path("shop.order");
    let deeper = path("shop.order.outbox.TellRequested");
    assert!(!shallow.is_within(&deeper));
}

/// Given two unrelated paths, When compared, Then neither is within the other.
#[test]
fn is_within_false_for_unrelated_paths() {
    let a = path("shop.order.outbox");
    let b = path("shop.projection.checkpoint");
    assert!(!a.is_within(&b));
}

/// Given a family-level prefix, When every event type declared beneath it is
/// tested, Then each is within it — which is what a family-prefix search
/// selects, and the reason `is_within` is not narrowed to exact equality.
#[test]
fn is_within_true_for_a_family_prefix_matching_every_type_declared_under_it() {
    let family_prefix = path("saga.upstream");
    for declared in [
        EventType::new(Family::new("saga.upstream"), TypeName::new("OrderPlaced")),
        EventType::new(
            Family::new("saga.upstream"),
            TypeName::new("OrderCancelled"),
        ),
        EventType::new(
            Family::new("saga.upstream.detail"),
            TypeName::new("LineAdded"),
        ),
    ] {
        assert!(
            declared.to_path().is_within(&family_prefix),
            "{declared} is declared under `saga.upstream` and must be selected by that prefix"
        );
    }
}

// Parse errors — what a column value that is not a path is refused with

/// Given an empty string, When parsed, Then it is refused as `Empty` and the
/// message says a path needs at least one segment.
///
/// The wording is what a failed load surfaces to whoever reads the store's
/// error, so it is held to the exact text rather than to "some message".
#[test]
fn an_empty_string_is_refused_as_a_path_without_segments() {
    let refused = ""
        .parse::<MaterializedPath>()
        .expect_err("an empty string has no segment to read a type name from");

    assert!(
        matches!(refused, MaterializedPathParseError::Empty),
        "an empty string is the `Empty` refusal, not an empty segment: {refused:?}"
    );
    assert_eq!(
        refused.to_string(),
        "a materialized path must contain at least one segment"
    );
}

/// Given strings with an empty segment at the front, in the middle and at the
/// end, When parsed, Then each is refused as `EmptySegment` carrying the whole
/// input and the position of the first empty segment, and the message names
/// both.
#[test]
fn an_empty_segment_is_refused_with_the_input_and_its_position() {
    for (input, position) in [(".a", 0), ("a..b", 1), ("a.", 1), ("a.b..c", 2)] {
        let refused = input
            .parse::<MaterializedPath>()
            .expect_err("a path with an empty segment is not a canonical path");

        match &refused {
            MaterializedPathParseError::EmptySegment {
                input: carried,
                index,
            } => {
                assert_eq!(carried, input, "the refusal carries the input it refused");
                assert_eq!(*index, position, "{input:?} is empty at segment {position}");
            }
            MaterializedPathParseError::Empty => {
                panic!("{input:?} has segments, so it is not the `Empty` refusal")
            }
        }
        assert_eq!(
            refused.to_string(),
            format!("materialized path `{input}` has an empty segment at position {position}")
        );
    }
}

/// Given a parse refusal, When it is handled as a `dyn Error`, Then it is one,
/// its message is the same `Display` text, and it has no further source — the
/// refusal is about the string itself, with nothing underneath it to chain.
#[test]
fn a_parse_refusal_is_a_std_error_without_a_source() {
    let refused = "a..b"
        .parse::<MaterializedPath>()
        .expect_err("a path with an empty segment is refused");
    // `Send + Sync + 'static` is what lets a store carry the refusal inside
    // its own error type across an `.await`.
    let as_error: &(dyn Error + Send + Sync + 'static) = &refused;

    assert_eq!(as_error.to_string(), refused.to_string());
    assert!(as_error.source().is_none());
}

// matches_type / matches — a stored path against one declared identity

/// The identity the `matches` cases below are asked about.
const OPENED: EventType = EventType::new(Family::new("shop.order"), TypeName::new("Opened"));

/// Given a stored path whose segments are the declared family's segments
/// followed by its type name, When asked whether it is that declaration, Then
/// it is.
#[test]
fn a_path_matches_the_identity_it_is_the_canonical_form_of() {
    assert!(path("shop.order.Opened").matches_type(OPENED));
    assert!(OPENED.to_path().matches_type(OPENED));
}

/// Given a family one character longer than the declared one, When the paths
/// are matched in both directions, Then neither matches — the comparison is on
/// segment boundaries, not on a string prefix.
#[test]
fn a_family_that_only_shares_a_prefix_does_not_match() {
    let orders = EventType::new(Family::new("shop.orders"), TypeName::new("Opened"));

    assert!(!path("shop.orders.Opened").matches_type(OPENED));
    assert!(!path("shop.order.Opened").matches_type(orders));
}

/// Given a path that begins with the declared identity but goes on, or stops
/// before its type name, When matched, Then it does not match — an identity is
/// one exact path, not an ancestor of what lies beneath it.
#[test]
fn a_longer_or_shorter_path_does_not_match() {
    assert!(!path("shop.order.Opened.Extra").matches_type(OPENED));
    assert!(!path("shop.order").matches_type(OPENED));
    assert!(!path("order.Opened").matches_type(OPENED));
}

/// Given a declaration with an empty family, When its bare type name is matched
/// against it, Then it matches — an empty family contributes no segment, not
/// one empty segment.
#[test]
fn an_empty_family_contributes_no_segment() {
    let bare = EventType::new(Family::new(""), TypeName::new("Opened"));

    assert!(path("Opened").matches_type(bare));
    assert!(bare.to_path().matches_type(bare));
    assert!(!path("shop.Opened").matches_type(bare));
    assert!(!path("Opened").matches_type(OPENED));
}

/// Given two declarations in one family that differ only in their type name,
/// When one's path is matched against the other, Then it does not match.
#[test]
fn a_different_type_name_in_the_same_family_does_not_match() {
    let closed = EventType::new(Family::new("shop.order"), TypeName::new("Closed"));

    assert!(!path("shop.order.Opened").matches_type(closed));
    assert!(!path("shop.order.Closed").matches_type(OPENED));
}

/// Given a path split differently from the declaration but spelling the same
/// segments, When matched, Then it matches — a path is its segments, and the
/// last one is the type name.
#[test]
fn the_same_segments_match_however_the_declaration_splits_them() {
    let b_of_a = EventType::new(Family::new("a"), TypeName::new("b"));

    assert!(path("a.b").matches_type(b_of_a));
}

mod declared {
    use bytes::Bytes;
    use nitinol_contract::{Codec, Event, EventType, Family, Format, MediaType, TypeName};

    #[derive(Clone)]
    pub struct Opened;

    #[derive(Clone)]
    pub struct Closed;

    pub struct EmptyCodec;

    impl Format for EmptyCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    }

    impl Codec<Opened> for EmptyCodec {
        type Error = std::convert::Infallible;

        fn encode(_value: &Opened) -> Result<Bytes, Self::Error> {
            Ok(Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<Opened, Self::Error> {
            Ok(Opened)
        }
    }

    impl Codec<Closed> for EmptyCodec {
        type Error = std::convert::Infallible;

        fn encode(_value: &Closed) -> Result<Bytes, Self::Error> {
            Ok(Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<Closed, Self::Error> {
            Ok(Closed)
        }
    }

    impl Event for Opened {
        const EVENT_TYPE: EventType =
            EventType::new(Family::new("shop.order"), TypeName::new("Opened"));

        type Codec = EmptyCodec;
    }

    impl Event for Closed {
        const EVENT_TYPE: EventType =
            EventType::new(Family::new("shop.order"), TypeName::new("Closed"));

        type Codec = EmptyCodec;
    }
}

/// Given an event type, When a path is asked whether it is the one that type
/// declares, Then the answer is the one `matches_type` gives for the type's
/// `EVENT_TYPE`.
#[test]
fn matches_asks_about_the_identity_a_type_declares() {
    let stored = path("shop.order.Opened");

    assert!(stored.matches::<declared::Opened>());
    assert!(!stored.matches::<declared::Closed>());
}
