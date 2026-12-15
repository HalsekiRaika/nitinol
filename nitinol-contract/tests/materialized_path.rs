//! Contract tests for the owned [`MaterializedPath`].
//!
//! `MaterializedPath` is to [`EventType`] what `PathBuf` is to `Path`: the
//! owned form of the same validated canonical path. A row read back from a
//! store carries one; a declaration is a `&'static EventType`. The two are
//! related the std way — `Deref`, `Borrow`, `AsRef`, `From<&EventType>`,
//! `ToOwned` — and compare and hash on the canonical bytes, so a map keyed by
//! one is looked up with the other without building a key.
//!
//! `FromStr` is the store boundary's entrance. It applies the shape rule every
//! entrance shares and nothing more: a row may carry a framework record's
//! reserved path, so the namespace is not refused here.

use std::borrow::Borrow;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::error::Error;
use std::hash::{Hash, Hasher};

use nitinol_contract::{EventType, EventTypeParseError, MaterializedPath};

fn hash_of<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn path(s: &str) -> MaterializedPath {
    s.parse::<MaterializedPath>()
        .unwrap_or_else(|refused| panic!("`{s}` must parse as a MaterializedPath: {refused}"))
}

const PLACED: &EventType = EventType::new("shop.order.Placed");

// The owned form of a view: From<&EventType> / ToOwned / Deref

/// Given a declared path, When it is made owned through `ToOwned` and through
/// `From<&EventType>`, Then both are the same path and read back the
/// declaration's text.
#[test]
fn to_owned_and_from_agree_and_keep_the_text() {
    let owned: MaterializedPath = PLACED.to_owned();
    let from = MaterializedPath::from(PLACED);

    assert_eq!(owned, from);
    assert_eq!(owned.as_str(), "shop.order.Placed");
    assert_eq!(owned.to_string(), PLACED.to_string());
}

/// Given an owned path, When it is dereferenced, borrowed or viewed through
/// `AsRef`, Then each yields a view equal to the declaration it came from.
#[test]
fn deref_borrow_and_as_ref_yield_the_same_view() {
    let owned = PLACED.to_owned();

    let deref: &EventType = &owned;
    let borrowed: &EventType = owned.borrow();
    let as_ref: &EventType = owned.as_ref();

    assert_eq!(deref, PLACED);
    assert_eq!(borrowed, PLACED);
    assert_eq!(as_ref, PLACED);
}

/// Given an owned path, When the view's accessors are read through `Deref`,
/// Then they answer as the view does — the owned form adds no second reading.
#[test]
fn the_views_accessors_are_reached_through_deref() {
    let owned = path("shop.order.outbox.TellRequested");

    assert_eq!(owned.family().as_str(), "shop.order.outbox");
    assert_eq!(owned.type_name().as_str(), "TellRequested");
    let segments: Vec<&str> = owned.segments().collect();
    assert_eq!(segments, ["shop", "order", "outbox", "TellRequested"]);
}

/// Given an owned path and its clone, When compared, Then they are equal.
#[test]
fn a_clone_is_the_same_path() {
    let owned = path("saga.upstream.OrderEvent");
    assert_eq!(owned.clone(), owned);
}

// Equality between the owned form and the view

/// Given a row read back as an owned path and the declaration it was written
/// for, When compared in either direction, by value or against the declaration
/// reference, Then they are equal — a row is matched to a declaration by
/// equality.
#[test]
fn an_owned_path_equals_the_view_it_spells_in_both_directions() {
    let row = path("shop.order.Placed");

    assert!(row == *PLACED, "MaterializedPath == EventType");
    assert!(*PLACED == row, "EventType == MaterializedPath");
    assert!(row == PLACED, "MaterializedPath == &EventType");
    assert_eq!(*row, *PLACED, "the dereferenced row is the declared view");
}

/// Given rows that differ from the declaration by a family only sharing a
/// string prefix, by a further segment, by a missing segment, or by the type
/// name, When compared, Then none equals it — a declaration is one exact path.
#[test]
fn an_owned_path_differing_in_any_segment_is_not_equal() {
    for other in [
        "shop.orders.Placed",
        "shop.order.Placed.Extra",
        "shop.order",
        "order.Placed",
        "shop.order.Cancelled",
    ] {
        let row = path(other);
        assert!(row != *PLACED, "{other:?} is not `shop.order.Placed`");
        assert!(*PLACED != row, "`shop.order.Placed` is not {other:?}");
        assert!(row != PLACED, "{other:?} is not the declaration");
    }
}

/// Given a declaration with an empty family, When its bare type name is read
/// back, Then the two are equal, and a path with a family is not — an empty
/// family contributes no segment.
#[test]
fn an_empty_family_contributes_no_segment() {
    let bare = EventType::new("Opened");

    assert!(path("Opened") == bare);
    assert!(path("shop.Opened") != bare);
    assert!(path("Opened") != EventType::new("shop.Opened"));
}

// The Borrow contract — a map keyed by one form is looked up with the other

/// Given an owned path and the view of the same text, When hashed, Then the
/// hashes are equal — what `Borrow<EventType>` requires of the owned form.
#[test]
fn the_owned_form_and_the_view_hash_equally() {
    for text in ["shop.order.Placed", "Opened", "nitinol.saga.Outbox"] {
        let owned = path(text);
        let view = EventType::try_from_str(text).expect("a canonical path");

        assert_eq!(hash_of(&owned), hash_of(view), "{text:?}");
    }
}

/// Given a map keyed by owned paths, When it is looked up with a declaration
/// and with the view of a row, Then both hit the entry, and a different path
/// misses.
#[test]
fn a_map_keyed_by_owned_paths_is_looked_up_with_a_view() {
    let mut by_path: HashMap<MaterializedPath, &str> = HashMap::new();
    by_path.insert(PLACED.to_owned(), "placed");

    let row = path("shop.order.Placed");

    assert_eq!(
        by_path.get(PLACED),
        Some(&"placed"),
        "looked up with a declaration"
    );
    assert_eq!(
        by_path.get(&*row),
        Some(&"placed"),
        "looked up with a row's view"
    );
    assert_eq!(
        by_path.get(EventType::new("shop.orders.Placed")),
        None,
        "a different path finds nothing"
    );
}

/// Given a map keyed by `&'static EventType` declarations, When it is looked up
/// with the view of an owned row, Then it hits, and a different row misses.
#[test]
fn a_map_keyed_by_declarations_is_looked_up_with_a_rows_view() {
    let mut by_declaration: HashMap<&'static EventType, &str> = HashMap::new();
    by_declaration.insert(PLACED, "placed");

    let row = path("shop.order.Placed");
    let other = path("shop.order.Cancelled");

    assert_eq!(by_declaration.get(&*row), Some(&"placed"));
    assert_eq!(by_declaration.get(&*other), None);
}

/// Given owned paths and their views, When sorted, Then the order is the order
/// of the canonical text on both forms.
#[test]
fn ordering_is_the_ordering_of_the_canonical_text() {
    let texts = [
        "shop.order.b",
        "shop.Order.a",
        "shop.order",
        "a.Z",
        "a.a",
        "Z",
    ];

    let mut owned: Vec<MaterializedPath> = texts.iter().copied().map(path).collect();
    owned.sort();
    let mut as_text = texts.to_vec();
    as_text.sort();

    let sorted: Vec<&str> = owned.iter().map(|p| p.as_str()).collect();
    assert_eq!(sorted, as_text);
}

// String round-trip — Display / FromStr

/// Given canonical strings of every shape, When parsed and re-rendered, Then
/// the original string is reproduced exactly.
#[test]
fn parse_then_display_round_trips() {
    for s in [
        "shop.order.outbox.TellRequested",
        "shop.Opened",
        "Incremented",
    ] {
        assert_eq!(path(s).to_string(), s);
    }
}

/// Given a declaration made owned, When its text is parsed back, Then the
/// parsed path equals the owned one.
#[test]
fn an_owned_declaration_round_trips_through_parse() {
    let owned = PLACED.to_owned();
    assert_eq!(path(&owned.to_string()), owned);
}

// is_within — reached through Deref

/// Given owned paths, When asked about an ancestor, Then the answer is decided
/// on segment boundaries, whether the ancestor is owned or a view.
#[test]
fn is_within_is_decided_on_segment_boundaries() {
    let child = path("shop.order.outbox.TellRequested");

    assert!(child.is_within(&path("shop.order")));
    assert!(child.is_within(EventType::new("shop.order")));
    assert!(child.is_within(&child));
    assert!(!path("shop.orderx.outbox").is_within(&path("shop.order")));
    assert!(!path("shop.order").is_within(&child));
    assert!(!path("saga.upstream.OrderCancelled").is_within(&path("saga.upstream.OrderPlaced")));
}

/// Given a family-level prefix, When every event type declared beneath it is
/// tested, Then each is within it — which is what a family-prefix search
/// selects, and the reason `is_within` is not narrowed to equality.
#[test]
fn is_within_selects_every_type_declared_under_a_family_prefix() {
    let family_prefix = path("saga.upstream");
    for declared in [
        EventType::new("saga.upstream.OrderPlaced"),
        EventType::new("saga.upstream.OrderCancelled"),
        EventType::new("saga.upstream.detail.LineAdded"),
    ] {
        assert!(
            declared.is_within(&family_prefix),
            "{declared} is declared under `saga.upstream` and must be selected by that prefix"
        );
    }
}

// The shape rule at the store boundary — the same answers as the view entrance

/// Inputs covering every rule, accepted and refused, including a reserved path.
const INPUTS: &[&str] = &[
    "a",
    "a.b",
    "shop.order.Placed",
    "nitinol",
    "nitinol.saga.Outbox",
    "",
    ".",
    "..",
    ".a",
    "a.",
    "a..b",
    "a.b..c",
    "shop.order.Placed\r\n",
    "shop. order",
    "a%b",
    "café",
    "1a",
    "a._b",
    "a-b.c_d",
];

/// The refusal's variant, input and position, so that two refusals agree only
/// when they are the same refusal.
fn reason(refused: &EventTypeParseError) -> Option<(&'static str, String, usize)> {
    match refused {
        EventTypeParseError::Empty => None,
        EventTypeParseError::EmptySegment { input, index } => {
            Some(("EmptySegment", input.clone(), *index))
        }
        EventTypeParseError::ForbiddenByte { input, position } => {
            Some(("ForbiddenByte", input.clone(), *position))
        }
        EventTypeParseError::SegmentNotLedByLetter { input, index } => {
            Some(("SegmentNotLedByLetter", input.clone(), *index))
        }
    }
}

/// Given every input, When it goes through `MaterializedPath::from_str` and
/// through `EventType::try_from_str`, Then both accept the same inputs with the
/// same text, and refuse the same inputs for the same reason and message.
#[test]
fn from_str_and_try_from_str_agree_on_every_input() {
    for input in INPUTS {
        match (
            input.parse::<MaterializedPath>(),
            EventType::try_from_str(input),
        ) {
            (Ok(owned), Ok(view)) => {
                assert_eq!(owned.as_str(), *input);
                assert_eq!(*owned, *view, "{input:?}");
            }
            (Err(owned), Err(view)) => {
                assert_eq!(reason(&owned), reason(&view), "{input:?}");
                assert_eq!(owned.to_string(), view.to_string(), "{input:?}");
            }
            (owned, view) => panic!(
                "the two runtime entrances disagree on {input:?}: from_str gave {owned:?}, \
                 try_from_str gave {view:?}"
            ),
        }
    }
}

/// Given a reserved path, When parsed at the store boundary, Then it is
/// accepted: a row may legitimately carry a framework record's path.
#[test]
fn from_str_accepts_a_reserved_path() {
    let row = path("nitinol.saga.Outbox");
    assert_eq!(row.as_str(), "nitinol.saga.Outbox");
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
        matches!(refused, EventTypeParseError::Empty),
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
            EventTypeParseError::EmptySegment {
                input: carried,
                index,
            } => {
                assert_eq!(carried, input, "the refusal carries the input it refused");
                assert_eq!(*index, position, "{input:?} is empty at segment {position}");
            }
            other @ (EventTypeParseError::Empty
            | EventTypeParseError::ForbiddenByte { .. }
            | EventTypeParseError::SegmentNotLedByLetter { .. }) => {
                panic!("{input:?} has an empty segment, and was refused as {other:?}")
            }
        }
        assert_eq!(
            refused.to_string(),
            format!("materialized path `{input}` has an empty segment at position {position}")
        );
    }
}

/// Given column values holding a line break, a space, or a segment led by a
/// digit, When parsed, Then each is refused carrying the whole input, as a
/// forbidden byte at its offset or as a badly led segment at its index.
#[test]
fn a_path_outside_the_segment_alphabet_is_refused_with_the_input_and_its_position() {
    for (input, expected) in [
        ("shop.order.Placed\r\n", ("ForbiddenByte", 17)),
        ("shop. order", ("ForbiddenByte", 5)),
        ("a.b.9c", ("SegmentNotLedByLetter", 2)),
    ] {
        let refused = input
            .parse::<MaterializedPath>()
            .expect_err("a segment holds only ASCII letters, digits, `_` and `-`, led by a letter");

        assert_eq!(
            reason(&refused),
            Some((expected.0, input.to_owned(), expected.1)),
            "{input:?} is refused as {} at {}",
            expected.0,
            expected.1
        );
    }
}

/// Given column values refused for a forbidden byte or a badly led segment,
/// When the refusal is rendered, Then the message names the input escaped and
/// in backticks, and the position — and holds no control character of its
/// own, so a refused line break cannot split the log line it is written to.
#[test]
fn a_refusal_outside_the_segment_alphabet_names_the_escaped_input_and_its_position() {
    for (input, position) in [
        ("shop.order.Placed\r\n", 17),
        ("shop. order", 5),
        ("a\tb", 1),
        ("a.b.9c", 2),
    ] {
        let message = input
            .parse::<MaterializedPath>()
            .expect_err("the input is outside the segment alphabet")
            .to_string();

        let escaped = format!("`{}`", input.escape_debug());
        assert!(
            message.contains(&escaped),
            "the message names {escaped}, and it was {message:?}"
        );
        assert!(
            message.contains(&position.to_string()),
            "the message names position {position}, and it was {message:?}"
        );
        assert!(
            !message.chars().any(char::is_control),
            "the message holds no control character, and it was {message:?}"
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

// A row matched to what a type declares, by equality

mod declared {
    use bytes::Bytes;
    use nitinol_contract::{Codec, Event, EventType, Format, MediaType};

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
        const EVENT_TYPE: &'static EventType = EventType::new("shop.order.Opened");

        type Codec = EmptyCodec;
    }

    impl Event for Closed {
        const EVENT_TYPE: &'static EventType = EventType::new("shop.order.Closed");

        type Codec = EmptyCodec;
    }
}

/// Given a row and two event types, When the row is compared with each type's
/// `EVENT_TYPE`, Then it equals the one it was written for and not the other.
#[test]
fn a_row_is_matched_to_the_type_that_declares_it_by_equality() {
    use nitinol_contract::Event;

    let row = path("shop.order.Opened");

    assert!(row == <declared::Opened as Event>::EVENT_TYPE);
    assert!(*row == *<declared::Opened as Event>::EVENT_TYPE);
    assert!(row != <declared::Closed as Event>::EVENT_TYPE);
}
