//! Contract tests for [`EventType`] — the validated view of the one canonical
//! path a journal's `event_type` column is written in.
//!
//! An `EventType` is a path such as `shop.order.Placed` and nothing else. The
//! last segment is the type name and every segment before it is the family, so
//! a canonical path decomposes structurally and without ambiguity: one path,
//! one reading, one declaration.
//!
//! # One validator, three entrances
//!
//! - [`EventType::new`] takes a `&'static str` and is `const`: a declaration is
//!   `&'static EventType`, and a malformed literal panics (a compile error when
//!   the constant holding it is evaluated).
//! - [`EventType::try_from_str`] takes any `&str` and reports the refusal as an
//!   [`EventTypeParseError`].
//! - `str::parse::<MaterializedPath>()` is the owned form's entrance, and is
//!   held to the same answers by `materialized_path.rs`.
//!
//! All three apply the same shape rule: non-empty, no leading, trailing or
//! consecutive `.`, and every segment an ASCII letter followed by ASCII
//! letters, digits, `_` and `-`. Only `new` also refuses the reserved
//! namespace; that refusal is pinned in `reserved_namespace.rs`.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use nitinol_contract::{EventType, EventTypeParseError};

fn hash_of<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn view(path: &str) -> &EventType {
    EventType::try_from_str(path)
        .unwrap_or_else(|refused| panic!("{path:?} is a canonical path: {refused}"))
}

/// Every shape a canonical path has: a deep family, a one-segment family, and
/// no family at all.
const EVERY_SHAPE: [&EventType; 3] = [
    EventType::new("shop.order.outbox.TellRequested"),
    EventType::new("shop.Opened"),
    EventType::new("Incremented"),
];

// Declarations are `&'static EventType`, built while a constant is evaluated

const DECLARED_CONST: &EventType = EventType::new("shop.order.outbox.Scheduled");
static DECLARED_STATIC: &EventType = EventType::new("shop.order.outbox.Scheduled");

trait Declares {
    const EVENT_TYPE: &'static EventType;
}

struct Scheduled;

impl Declares for Scheduled {
    const EVENT_TYPE: &'static EventType = EventType::new("shop.order.outbox.Scheduled");
}

/// Given a path declared in a `const`, a `static` and an associated const, When
/// each is read at run time, Then each is the literal it was declared with —
/// `new` is usable wherever a declaration is written.
#[test]
fn a_declaration_is_a_static_view_built_in_every_const_context() {
    for declared in [DECLARED_CONST, DECLARED_STATIC, Scheduled::EVENT_TYPE] {
        assert_eq!(declared.as_str(), "shop.order.outbox.Scheduled");
    }
}

// Accessors: as_str, family, type_name, segments

/// Given a path, When `as_str` is read, Then it is the canonical path itself,
/// byte for byte.
#[test]
fn as_str_is_the_canonical_path() {
    assert_eq!(
        EventType::new("shop.order.outbox.TellRequested").as_str(),
        "shop.order.outbox.TellRequested"
    );
    assert_eq!(view("Incremented").as_str(), "Incremented");
}

/// Given a path of every shape, When it is split, Then the last segment is the
/// type name and everything before it is the family.
#[test]
fn the_last_segment_is_the_type_name_and_the_rest_is_the_family() {
    for (path, family, type_name) in [
        (
            "shop.order.outbox.TellRequested",
            "shop.order.outbox",
            "TellRequested",
        ),
        ("shop.Opened", "shop", "Opened"),
        ("a.b.C", "a.b", "C"),
    ] {
        let et = view(path);
        assert_eq!(et.family().as_str(), family, "the family of {path:?}");
        assert_eq!(
            et.type_name().as_str(),
            type_name,
            "the type name of {path:?}"
        );
    }
}

/// Given a single-segment path, When it is split, Then the family is empty and
/// the one segment is the type name — an empty family contributes no segment.
#[test]
fn a_single_segment_path_has_an_empty_family() {
    let bare = EventType::new("Opened");

    assert_eq!(bare.family().as_str(), "");
    assert_eq!(bare.type_name().as_str(), "Opened");
}

/// Given a family and a type name read from a path, When they are displayed,
/// Then each renders as the text it was read as.
#[test]
fn family_and_type_name_display_as_their_text() {
    let et = EventType::new("shop.order.Placed");

    assert_eq!(et.family().to_string(), "shop.order");
    assert_eq!(et.type_name().to_string(), "Placed");
}

/// Given a path of every shape, When its family and type name are rejoined,
/// Then the original path comes back — the split loses nothing and adds
/// nothing.
#[test]
fn family_and_type_name_rejoin_into_the_path() {
    for et in EVERY_SHAPE {
        let family = et.family().as_str();
        let rejoined = if family.is_empty() {
            et.type_name().as_str().to_owned()
        } else {
            format!("{family}.{}", et.type_name().as_str())
        };
        assert_eq!(rejoined, et.as_str());
    }
}

/// Given a path, When its segments are listed, Then they are the `.`-separated
/// pieces in order, and a single-segment path has exactly one.
#[test]
fn segments_are_the_dot_separated_pieces_in_order() {
    let deep: Vec<&str> = EventType::new("shop.order.Placed").segments().collect();
    assert_eq!(deep, ["shop", "order", "Placed"]);

    let bare: Vec<&str> = EventType::new("Opened").segments().collect();
    assert_eq!(bare, ["Opened"]);
}

// is_within — prefix on `.` segment boundaries

/// Given a path beneath an ancestor on a segment boundary, When asked, Then it
/// is within that ancestor.
#[test]
fn is_within_is_true_for_a_descendant_on_a_segment_boundary() {
    assert!(view("shop.order").is_within(view("shop")));
    assert!(EventType::new("shop.order.outbox.TellRequested").is_within(view("shop.order")));
}

/// Given a path equal to the ancestor, When asked, Then it is within it — a
/// path contains itself.
#[test]
fn is_within_is_true_for_the_path_itself() {
    let et = EventType::new("shop.order.Placed");
    assert!(et.is_within(et));
}

/// Given a path that shares a raw string prefix with the ancestor but crosses
/// no segment boundary, When asked, Then it is NOT within (`shop.orders` is not
/// under `shop.order`).
#[test]
fn is_within_is_false_for_a_raw_prefix_without_a_segment_boundary() {
    assert!(!view("shop.orders").is_within(view("shop.order")));
    assert!(!view("shop.orders.Placed").is_within(view("shop.order")));
}

/// Given an ancestor deeper than the path, When asked, Then the shallower path
/// is NOT within the deeper one — direction matters.
#[test]
fn is_within_is_false_when_the_ancestor_is_deeper() {
    assert!(!view("shop.order").is_within(view("shop.order.Placed")));
}

/// Given two unrelated paths, When asked, Then neither is within the other.
#[test]
fn is_within_is_false_for_unrelated_paths() {
    assert!(!view("shop.order").is_within(view("shop.projection")));
    assert!(!view("shop.projection").is_within(view("shop.order")));
}

// Family::is_within keeps its segment-boundary answer on the view

/// Given the families of two paths, When one is asked whether it lies within
/// the other, Then the answer is decided on segment boundaries, as before.
#[test]
fn family_is_within_is_decided_on_segment_boundaries() {
    let outbox = EventType::new("shop.order.outbox.Told");
    let order = EventType::new("shop.order.Placed");
    let orderx = EventType::new("shop.orderx.Placed");
    let projection = EventType::new("shop.projection.Moved");

    assert!(outbox.family().is_within(order.family()));
    assert!(order.family().is_within(order.family()));
    assert!(!orderx.family().is_within(order.family()));
    assert!(!order.family().is_within(outbox.family()));
    assert!(!order.family().is_within(projection.family()));
}

// Eq / Hash / Ord — on the canonical bytes

/// Given the same path reached through two entrances, one a `'static` literal
/// and one a runtime `String`, When compared, Then they are equal and hash
/// equally — equality is on the bytes, not on where they live.
#[test]
fn equality_and_hash_are_on_the_bytes_not_the_address() {
    let runtime = String::from("saga.upstream.OrderEvent");
    let declared = EventType::new("saga.upstream.OrderEvent");
    let parsed = view(&runtime);

    assert_eq!(declared, parsed);
    assert_eq!(hash_of(declared), hash_of(parsed));
}

/// Given two paths differing only in the type name, or only in the family, When
/// compared, Then they are not equal.
#[test]
fn paths_differing_in_either_part_are_not_equal() {
    let order_event = EventType::new("saga.upstream.OrderEvent");

    assert_ne!(order_event, EventType::new("saga.upstream.PaymentEvent"));
    assert_ne!(order_event, EventType::new("saga.downstream.OrderEvent"));
}

/// Given distinct paths, When inserted into a `HashSet`, Then each is a
/// distinct member, and inserting one again adds nothing.
#[test]
fn a_hash_set_distinguishes_paths() {
    let mut set: HashSet<&EventType> = EVERY_SHAPE.into_iter().collect();
    set.insert(view("shop.Opened"));

    assert_eq!(set.len(), 3);
}

/// Given a set of paths, When sorted as `EventType`s and as `str`s, Then the
/// two orders agree — ordering is the canonical bytes' ordering.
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

    let mut as_views: Vec<&EventType> = texts.iter().copied().map(view).collect();
    as_views.sort();
    let mut as_text = texts.to_vec();
    as_text.sort();

    let sorted_views: Vec<&str> = as_views.iter().map(|et| et.as_str()).collect();
    assert_eq!(sorted_views, as_text);
}

// Display / Debug — the path, one way

/// Given a path of every shape, When displayed, Then it renders as the
/// canonical path, with no prefix for an empty family.
#[test]
fn display_renders_the_canonical_path() {
    assert_eq!(
        EventType::new("shop.order.outbox.TellRequested").to_string(),
        "shop.order.outbox.TellRequested"
    );
    assert_eq!(EventType::new("Incremented").to_string(), "Incremented");
    for et in EVERY_SHAPE {
        assert_eq!(et.to_string(), et.as_str());
    }
}

/// Given a path, When debug-formatted, Then the output shows the path — a
/// failing assertion names the event type as it is written down.
#[test]
fn debug_shows_the_path() {
    let debugged = format!("{:?}", EventType::new("shop.order.Placed"));

    assert!(
        debugged.contains("shop.order.Placed"),
        "Debug must print the path, and it printed {debugged:?}"
    );
}

// The shape rule, through the runtime view entrance

/// Shapes every entrance accepts: one segment, several segments, and names
/// that only look like the reserved root (the runtime entrance does not refuse
/// the namespace, so a reserved path is accepted here too).
const ACCEPTED: &[&str] = &[
    "a",
    "Opened",
    "a.b",
    "shop.order.Placed",
    "shop.order.outbox.TellRequested",
    "nitinolx.Opened",
    "nitinol.saga.Outbox",
    "nitinol.saga.schedule",
    "conformance.ledger.fact",
    "snapshot.counter.CounterSnapshot",
    "a-b.c_d",
    "x1.Y2",
    "Z9_-.b",
];

/// Shapes every entrance refuses, with the position of the first empty
/// segment (`None` for the empty string).
const REFUSED: &[(&str, Option<usize>)] = &[
    ("", None),
    (".", Some(0)),
    (".a", Some(0)),
    ("a.", Some(1)),
    ("a..b", Some(1)),
    ("a.b..c", Some(2)),
    ("..", Some(0)),
    // The empty segment comes before the forbidden byte or the badly led
    // segment, and the first violation found is the one reported.
    ("a..b c", Some(1)),
    ("a..1", Some(1)),
];

/// Paths holding a byte no segment may hold, with the byte offset of the first
/// one. Whitespace and control characters, the separators other path grammars
/// use, the pattern wildcard `%` and non-ASCII text are all outside the
/// segment alphabet; a non-ASCII character is reported at its first byte. A
/// segment led by whitespace is refused for the byte, not for its lead.
const FORBIDDEN_BYTE: &[(&str, usize)] = &[
    ("shop.order.Placed\r\n", 17),
    ("shop. order", 5),
    (" a", 0),
    ("a.b. c", 4),
    ("a\tb", 1),
    ("a\u{0}b", 1),
    ("a\u{7f}b", 1),
    ("a/b", 1),
    ("a:b", 1),
    ("a%b", 1),
    ("café", 3),
    // The forbidden byte comes before the empty segment.
    ("a b..c", 1),
];

/// Paths with a segment led by a byte of the segment alphabet that is not an
/// ASCII letter — a digit, `_` or `-` — with the zero-based index of the first
/// such segment.
const NOT_LED_BY_LETTER: &[(&str, usize)] = &[
    ("1a", 0),
    ("_a", 0),
    ("-a", 0),
    ("a._b", 1),
    ("a.-b", 1),
    ("a.b.9c", 2),
    // The badly led segment comes before the forbidden byte.
    ("a.1 b", 1),
];

/// Given every accepted shape, When it goes through `try_from_str`, Then it is
/// accepted and the view reads back exactly the input.
#[test]
fn try_from_str_accepts_every_well_formed_path_unchanged() {
    for input in ACCEPTED {
        let et = EventType::try_from_str(input)
            .unwrap_or_else(|refused| panic!("{input:?} is well formed: {refused}"));
        assert_eq!(et.as_str(), *input);
    }
}

/// Given every refused shape, When it goes through `try_from_str`, Then it is
/// refused as `Empty` (empty input) or as `EmptySegment` carrying the input and
/// the position of its first empty segment.
#[test]
fn try_from_str_refuses_every_malformed_path_with_its_reason() {
    for (input, position) in REFUSED {
        let refused = EventType::try_from_str(input)
            .expect_err("a path that is empty or has an empty segment is not canonical");

        match (&refused, position) {
            (EventTypeParseError::Empty, None) => {}
            (
                EventTypeParseError::EmptySegment {
                    input: carried,
                    index,
                },
                Some(position),
            ) => {
                assert_eq!(carried, input, "the refusal carries the input it refused");
                assert_eq!(index, position, "{input:?} is empty at segment {position}");
            }
            (other, expected) => panic!(
                "{input:?} must be refused as {} and was refused as {other:?}",
                if expected.is_some() {
                    "EmptySegment"
                } else {
                    "Empty"
                }
            ),
        }
    }
}

/// Given every path holding a byte outside the segment alphabet, When it goes
/// through `try_from_str`, Then it is refused as `ForbiddenByte` carrying the
/// input and the byte offset of the first such byte.
#[test]
fn try_from_str_refuses_a_forbidden_byte_with_its_position() {
    for (input, expected) in FORBIDDEN_BYTE {
        let refused = EventType::try_from_str(input)
            .expect_err("a segment holds only ASCII letters, digits, `_` and `-`");

        match &refused {
            EventTypeParseError::ForbiddenByte {
                input: carried,
                position,
            } => {
                assert_eq!(carried, input, "the refusal carries the input it refused");
                assert_eq!(
                    position, expected,
                    "{input:?} holds its first forbidden byte at {expected}"
                );
            }
            other => {
                panic!("{input:?} must be refused as ForbiddenByte and was refused as {other:?}")
            }
        }
    }
}

/// Given every path with a segment led by a digit, `_` or `-`, When it goes
/// through `try_from_str`, Then it is refused as `SegmentNotLedByLetter`
/// carrying the input and the index of the first such segment.
#[test]
fn try_from_str_refuses_a_segment_not_led_by_a_letter_with_its_index() {
    for (input, expected) in NOT_LED_BY_LETTER {
        let refused =
            EventType::try_from_str(input).expect_err("every segment is led by an ASCII letter");

        match &refused {
            EventTypeParseError::SegmentNotLedByLetter {
                input: carried,
                index,
            } => {
                assert_eq!(carried, input, "the refusal carries the input it refused");
                assert_eq!(
                    index, expected,
                    "{input:?} has its first badly led segment at {expected}"
                );
            }
            other => panic!(
                "{input:?} must be refused as SegmentNotLedByLetter and was refused as {other:?}"
            ),
        }
    }
}

/// Given a path built at run time from a runtime `String`, When it goes through
/// `try_from_str`, Then the view borrows from that string — no `'static` input
/// is needed on the runtime entrance.
#[test]
fn try_from_str_borrows_a_runtime_string() {
    let owned = format!("{}.{}", "shop.order", "Placed");
    let et = EventType::try_from_str(&owned).expect("a runtime string forms a valid path");

    assert_eq!(et, EventType::new("shop.order.Placed"));
}

// The shape rule, through the `const` entrance: a refusal is a panic

/// Given every shape `try_from_str` accepts outside the reserved namespace,
/// When it is passed to `new`, Then `new` accepts it unchanged — the two
/// entrances share one shape rule.
#[test]
fn new_accepts_every_well_formed_path_outside_the_reserved_namespace() {
    const OUTSIDE: &[&str] = &[
        "a",
        "Opened",
        "a.b",
        "shop.order.Placed",
        "shop.order.outbox.TellRequested",
        "nitinolx.Opened",
        "conformance.ledger.fact",
        "snapshot.counter.CounterSnapshot",
        "a-b.c_d",
        "x1.Y2",
        "Z9_-.b",
    ];
    for input in OUTSIDE {
        assert_eq!(EventType::new(input).as_str(), *input);
    }
}

/// Given every shape `try_from_str` refuses, When it is passed to `new` at run
/// time, Then `new` panics — the shape rule is the same on every entrance.
#[test]
fn new_panics_on_every_malformed_path() {
    for (input, _) in REFUSED {
        let refused = std::panic::catch_unwind(|| EventType::new(input));
        assert!(
            refused.is_err(),
            "{input:?} is not a canonical path, and `new` accepted it"
        );
    }
}

/// Given every path `try_from_str` refuses for a forbidden byte or for a
/// segment not led by a letter, When it is passed to `new` at run time, Then
/// `new` panics — the segment alphabet is the same on every entrance.
#[test]
fn new_panics_on_every_path_outside_the_segment_alphabet() {
    let forbidden = FORBIDDEN_BYTE.iter().map(|(input, _)| input);
    let not_led = NOT_LED_BY_LETTER.iter().map(|(input, _)| input);
    for input in forbidden.chain(not_led) {
        let refused = std::panic::catch_unwind(|| EventType::new(input));
        assert!(
            refused.is_err(),
            "{input:?} is outside the segment alphabet, and `new` accepted it"
        );
    }
}

/// Given a path ending in a line break, When `new` is called with it at run
/// time, Then it panics rather than producing a view that would split a log
/// line or a lock document.
#[test]
#[should_panic]
fn new_with_a_trailing_line_break_panics_at_run_time() {
    let _ = EventType::new("shop.order.Placed\r\n");
}

/// Given a path with a space inside a segment, When `new` is called with it at
/// run time, Then it panics.
#[test]
#[should_panic]
fn new_with_a_space_in_a_segment_panics_at_run_time() {
    let _ = EventType::new("shop. order");
}

/// Given a path with consecutive dots, When `new` is called with it at run
/// time, Then it panics at run time rather than producing a view of a
/// malformed path.
#[test]
#[should_panic]
fn new_with_consecutive_dots_panics_at_run_time() {
    let _ = EventType::new("a..b");
}

/// Given an empty path, When `new` is called with it at run time, Then it
/// panics: an empty path has no type name.
#[test]
#[should_panic]
fn new_with_an_empty_path_panics_at_run_time() {
    let _ = EventType::new("");
}
