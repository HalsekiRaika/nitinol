//! Event identity: the [`EventType`] view of a canonical path, and the
//! [`Family`] and [`TypeName`] it divides into.
//!
//! # The grammar a journal's `event_type` column is written in
//!
//! An event type is written down as one canonical path, such as
//! `shop.order.Placed`: one or more non-empty segments joined by `.`. **The last
//! segment is the type name, and every segment before it is the family**; a
//! path of one segment has an empty family. One path, one reading, one
//! declaration.
//!
//! A segment is an ASCII letter followed by any number of ASCII letters,
//! digits, `_` and `-`. Nothing else — no whitespace, no control character,
//! no other punctuation, no non-ASCII text — may appear in a path, so a path
//! is written into a log line, a lock document or a byte-wise collated column
//! exactly as it reads.
//!
//! # A view and its owned form
//!
//! [`EventType`] and [`MaterializedPath`] are to a canonical path what
//! [`std::path::Path`] and [`std::path::PathBuf`] are to a file path, except
//! that both sides are validated: an `&EventType` borrows a path and a
//! `MaterializedPath` owns one, and each only ever holds a canonical path.
//!
//! - A declaration is a `&'static EventType` built from a literal by
//!   [`EventType::new`].
//! - A row read back from storage carries a `MaterializedPath`, parsed with
//!   [`str::parse`].
//! - A `MaterializedPath` dereferences to the `&EventType` it owns, and an
//!   `&EventType` becomes a `MaterializedPath` with [`ToOwned::to_owned`].
//!
//! Both compare, hash and order as the path's text does, so a map keyed by
//! either form is looked up with the other without allocating, and a row is
//! matched to a declaration with `==`.
//!
//! # Three entrances, one rule
//!
//! Every path passes the same shape rule, whichever way it comes in: it is
//! non-empty, it has no leading, trailing or consecutive `.`, and each of its
//! segments is an ASCII letter followed by ASCII letters, digits, `_` and `-`.
//!
//! - [`EventType::new`] takes a `&'static str`, and additionally refuses the
//!   reserved namespace. In a `const` or a `static`, including a trait's
//!   associated constant, a refused path is a compile error.
//! - [`EventType::try_from_str`] borrows a runtime string.
//! - [`MaterializedPath`]'s `FromStr` reads a row at the store boundary.
//!
//! The two runtime entrances do not refuse the reserved namespace: rows the
//! framework writes for itself legitimately carry those paths. Both report a
//! refusal as an [`EventTypeParseError`].
//!
//! # The reserved namespace
//!
//! `nitinol` and everything beneath it belong to the framework, and a domain
//! names neither an event type nor a stream key there. The law — the root,
//! [`RESERVED_NAMESPACE`], and the boundary that decides membership,
//! [`is_within_reserved_namespace`] — is defined here as part of the identity
//! a domain promises the machinery. It has two enforcement points, each placed
//! with the side that learns the name: a path is refused by [`EventType::new`]
//! and [`EventRegistryEntry::event`] while the constant holding it is
//! evaluated, and a stream key is refused when the identifier is constructed,
//! by `nitinol-persistence`'s `reject_reserved_id`, which reads the same rule
//! from here.
//!
//! [`EventRegistryEntry::event`]: crate::EventRegistryEntry::event

use std::fmt;

use crate::materialized_path::MaterializedPath;

/// The path root the framework reserves for its own streams and event
/// types.
///
/// Public because it is the name application code must avoid, and the one a
/// rejection names back.
///
/// Defined here, beside [`EventType`], because [`EventType::new`] is the
/// compile-time enforcement point: it panics while the `const`/`static`
/// holding a reserved path is evaluated.
/// `nitinol-persistence`'s `reserved` module re-exports this for the
/// runtime-string enforcement point, `reject_reserved_id`.
pub const RESERVED_NAMESPACE: &str = "nitinol";

/// Is `path` the reserved root itself, or a name beneath it?
///
/// Membership is decided on `.`-delimited segment boundaries, so `nitinol.saga`
/// is within the namespace while `nitinolx` and `nitinol-1` are not. The empty
/// string is outside it.
///
/// `const` because a path is refused while the `const`/`static` holding it is
/// evaluated; the byte walk is the `.`-boundary rule spelled without the
/// non-`const` string helpers.
pub const fn is_within_reserved_namespace(path: &str) -> bool {
    let path = path.as_bytes();
    let root = RESERVED_NAMESPACE.as_bytes();
    if path.len() < root.len() {
        return false;
    }
    let mut i = 0;
    while i < root.len() {
        if path[i] != root[i] {
            return false;
        }
        i += 1;
    }
    path.len() == root.len() || path[root.len()] == b'.'
}

/// Why a string is not a canonical path.
pub(crate) enum Violation {
    /// The string is empty.
    Empty,
    /// The segment at `index`, counted from zero, is empty.
    EmptySegment { index: usize },
    /// The byte at `position`, counted from zero, is neither `.` nor an ASCII
    /// letter, digit, `_` or `-`.
    ForbiddenByte { position: usize },
    /// The segment at `index`, counted from zero, is led by a digit, `_` or
    /// `-` rather than by an ASCII letter.
    SegmentNotLedByLetter { index: usize },
}

/// The shape rule every path obeys, whichever entrance it comes through: it is
/// non-empty, every `.`-separated segment is non-empty — so there is no
/// leading, trailing or consecutive `.`, and the last segment, the type name,
/// is present — and every segment is an ASCII letter followed by ASCII
/// letters, digits, `_` and `-`.
///
/// The bytes are read once, front to back, and the violation reported is the
/// first one met. A byte outside the segment alphabet is reported as such
/// even when it leads a segment; a segment is reported as not led by a letter
/// only when its first byte is a digit, `_` or `-`.
pub(crate) const fn validate(bytes: &[u8]) -> Result<(), Violation> {
    if bytes.is_empty() {
        return Err(Violation::Empty);
    }
    let mut index = 0;
    let mut segment_len = 0;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'.' {
            if segment_len == 0 {
                return Err(Violation::EmptySegment { index });
            }
            index += 1;
            segment_len = 0;
        } else if !is_segment_byte(byte) {
            return Err(Violation::ForbiddenByte { position: i });
        } else if segment_len == 0 && !byte.is_ascii_alphabetic() {
            return Err(Violation::SegmentNotLedByLetter { index });
        } else {
            segment_len += 1;
        }
        i += 1;
    }
    if segment_len == 0 {
        return Err(Violation::EmptySegment { index });
    }
    Ok(())
}

/// May `byte` appear in a segment? A segment's first byte is further held to
/// being an ASCII letter.
const fn is_segment_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

/// The view of `path`, which [`validate`] has accepted.
///
/// The one place a `&str` becomes an `&EventType`. Every caller validates the
/// bytes first — or holds bytes that were validated when they were stored, as
/// [`MaterializedPath`] does — so an `&EventType` only ever points at a
/// canonical path.
pub(crate) const fn view_of_validated(path: &str) -> &EventType {
    // SAFETY: `EventType` is `#[repr(transparent)]` over `str`, so the two
    // references have the same layout and metadata, and the lifetime is
    // carried over unchanged.
    unsafe { &*(path as *const str as *const EventType) }
}

/// Error raised when a string is not a canonical path.
///
/// Returned by [`EventType::try_from_str`] and by [`MaterializedPath`]'s
/// `FromStr`, which apply the same rule and therefore refuse the same strings
/// for the same reason.
///
/// `Display` and `Error` are written out by hand so that the identity contract
/// takes on no dependency beyond `bytes`.
#[derive(Debug)]
pub enum EventTypeParseError {
    /// The input was empty.
    Empty,
    /// The input contained an empty segment.
    EmptySegment {
        /// The string that failed to parse.
        input: String,
        /// The zero-based position of the first empty segment.
        index: usize,
    },
    /// The input held a byte that is neither `.` nor an ASCII letter, digit,
    /// `_` or `-`.
    ForbiddenByte {
        /// The string that failed to parse.
        input: String,
        /// The zero-based byte offset of the first such byte; for a non-ASCII
        /// character, the offset of its first byte.
        position: usize,
    },
    /// The input had a segment led by a digit, `_` or `-` rather than by an
    /// ASCII letter.
    SegmentNotLedByLetter {
        /// The string that failed to parse.
        input: String,
        /// The zero-based position of the first such segment.
        index: usize,
    },
}

impl EventTypeParseError {
    pub(crate) fn of(violation: Violation, input: &str) -> Self {
        match violation {
            Violation::Empty => Self::Empty,
            Violation::EmptySegment { index } => Self::EmptySegment {
                input: input.to_owned(),
                index,
            },
            Violation::ForbiddenByte { position } => Self::ForbiddenByte {
                input: input.to_owned(),
                position,
            },
            Violation::SegmentNotLedByLetter { index } => Self::SegmentNotLedByLetter {
                input: input.to_owned(),
                index,
            },
        }
    }
}

// The input of a refusal for a forbidden byte may hold a line break or another
// control character, so it is escaped before it is written into a message
// that ends up in a log line.
impl fmt::Display for EventTypeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a materialized path must contain at least one segment"),
            Self::EmptySegment { input, index } => write!(
                f,
                "materialized path `{input}` has an empty segment at position {index}"
            ),
            Self::ForbiddenByte { input, position } => write!(
                f,
                "materialized path `{}` holds a byte other than an ASCII letter, digit, `_`, \
                 `-` or `.` at byte offset {position}",
                input.escape_debug()
            ),
            Self::SegmentNotLedByLetter { input, index } => write!(
                f,
                "materialized path `{}` has a segment not led by an ASCII letter at position \
                 {index}",
                input.escape_debug()
            ),
        }
    }
}

impl std::error::Error for EventTypeParseError {}

/// The identity of an event: a view of the canonical path it is written down
/// as, such as `shop.order.Placed`.
///
/// This is the whole of what a stored row's `event_type` column carries. Which
/// arm of an enum event a row holds is carried by the payload — the codec the
/// declaration names is what reads it back — so the column names the
/// declaration and the payload names the case.
///
/// Unsized, like [`str`]: it is always used behind a reference, and a
/// declaration is a `&'static EventType`. Its owned form is
/// [`MaterializedPath`].
///
/// Equality, hashing and ordering are those of the path's text.
#[repr(transparent)]
#[derive(PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventType(str);

impl EventType {
    /// The event type a declaration names, from its literal path.
    ///
    /// ```
    /// use nitinol_contract::EventType;
    ///
    /// const PLACED: &EventType = EventType::new("shop.order.Placed");
    ///
    /// assert_eq!(PLACED.family().as_str(), "shop.order");
    /// assert_eq!(PLACED.type_name().as_str(), "Placed");
    /// ```
    ///
    /// # Panics
    ///
    /// When `path` is not a canonical path — it is empty, it has a leading,
    /// trailing or consecutive `.`, it holds a byte other than an ASCII
    /// letter, digit, `_`, `-` or `.`, or one of its segments is not led by
    /// an ASCII letter — or when it lies within the `nitinol` reserved
    /// namespace, which belongs to the framework's own records.
    ///
    /// In a `const` or a `static`, including a trait's associated constant,
    /// the panic is a compile error, so a declaration cannot name a malformed
    /// or reserved path. Called anywhere else — even with a literal — it
    /// panics when the call runs. A path that is only known at run time is
    /// read with [`try_from_str`](Self::try_from_str) or parsed into a
    /// [`MaterializedPath`] instead, which report a malformed path as an
    /// error.
    pub const fn new(path: &'static str) -> &'static EventType {
        if is_within_reserved_namespace(path) {
            panic!(
                "a path within the `nitinol` reserved namespace belongs to framework-owned \
                 records; name the event type outside it"
            );
        }
        Self::well_formed(path)
    }

    /// The shape rule alone, for [`new`](Self::new) and the framework's
    /// reserved constructor.
    const fn well_formed(path: &'static str) -> &'static EventType {
        match validate(path.as_bytes()) {
            Ok(()) => view_of_validated(path),
            Err(Violation::Empty) => {
                panic!("an event type path must not be empty")
            }
            Err(Violation::EmptySegment { .. }) => {
                panic!("an event type path must not have a leading, trailing or consecutive '.'")
            }
            Err(Violation::ForbiddenByte { .. }) => {
                panic!(
                    "an event type path may contain only ASCII letters, digits, `_`, `-` and \
                     the `.` between segments"
                )
            }
            Err(Violation::SegmentNotLedByLetter { .. }) => {
                panic!("each segment of an event type path must be led by an ASCII letter")
            }
        }
    }

    /// The view of `path`, when it is a canonical path.
    ///
    /// Applies the same shape rule as [`new`](Self::new), and refuses the
    /// same strings `MaterializedPath`'s `FromStr` does. It does not refuse
    /// the reserved namespace: a path read at run time may be one the
    /// framework wrote for itself.
    pub fn try_from_str(path: &str) -> Result<&EventType, EventTypeParseError> {
        match validate(path.as_bytes()) {
            Ok(()) => Ok(view_of_validated(path)),
            Err(violation) => Err(EventTypeParseError::of(violation, path)),
        }
    }

    /// The canonical path, as written in the `event_type` column.
    pub const fn as_str(&self) -> &str {
        &self.0
    }

    /// The family: every segment before the last, empty for a path of one
    /// segment.
    pub fn family(&self) -> &Family {
        Family::view(self.split().0)
    }

    /// The type name: the last segment.
    pub fn type_name(&self) -> &TypeName {
        TypeName::view(self.split().1)
    }

    /// The path divided before its last segment.
    fn split(&self) -> (&str, &str) {
        self.0.rsplit_once('.').unwrap_or(("", &self.0))
    }

    /// Is `self` the path `ancestor` or one beneath it?
    ///
    /// Matching happens on `.`-delimited segment boundaries, so a raw string
    /// prefix that does not end a segment is rejected: `shop.order` is within
    /// `shop`, and `shop.orders` is not within `shop.order`.
    pub fn is_within(&self, ancestor: &EventType) -> bool {
        is_within_on_segments(&self.0, &ancestor.0)
    }

    /// The path's segments, in order; the last one is the type name.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('.')
    }

    /// The owned form of this path, as [`ToOwned::to_owned`] returns it.
    pub fn to_path(&self) -> MaterializedPath {
        self.to_owned()
    }
}

impl fmt::Display for EventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for EventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl ToOwned for EventType {
    type Owned = MaterializedPath;

    fn to_owned(&self) -> MaterializedPath {
        MaterializedPath::from(self)
    }
}

/// Is `path` the path `ancestor` or one beneath it, on segment boundaries?
fn is_within_on_segments(path: &str, ancestor: &str) -> bool {
    match path.strip_prefix(ancestor) {
        Some(rest) => rest.is_empty() || rest.starts_with('.'),
        None => false,
    }
}

/// The family of an [`EventType`]: the hierarchical dotted namespace before
/// its type name (e.g. `shop.order.outbox`), empty when the path has one
/// segment.
///
/// A view, borrowed from the path through [`EventType::family`].
#[repr(transparent)]
pub struct Family(str);

impl Family {
    /// The family part of a validated path.
    fn view(family: &str) -> &Family {
        // SAFETY: `Family` is `#[repr(transparent)]` over `str`, so the two
        // references have the same layout and metadata.
        unsafe { &*(family as *const str as *const Family) }
    }

    /// Returns the family name.
    pub const fn as_str(&self) -> &str {
        &self.0
    }

    /// Hierarchical prefix match on segment boundaries.
    ///
    /// Returns `true` when `self` equals `ancestor` or is one of its
    /// descendants. Matching happens on `.`-delimited segment boundaries, so a
    /// raw string prefix that does not end a segment is rejected
    /// (`shop.orderx` is not within `shop.order`).
    pub fn is_within(&self, ancestor: &Family) -> bool {
        is_within_on_segments(&self.0, &ancestor.0)
    }
}

impl fmt::Display for Family {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Family {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

/// The type name of an [`EventType`]: the last segment of its path, never
/// empty and never containing `.`.
///
/// A view, borrowed from the path through [`EventType::type_name`].
#[repr(transparent)]
pub struct TypeName(str);

impl TypeName {
    /// The type name part of a validated path.
    fn view(type_name: &str) -> &TypeName {
        // SAFETY: `TypeName` is `#[repr(transparent)]` over `str`, so the two
        // references have the same layout and metadata.
        unsafe { &*(type_name as *const str as *const TypeName) }
    }

    /// Returns the type name.
    pub const fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

/// Build an [`EventType`] inside the `nitinol` reserved namespace.
///
/// The framework persists records of its own, and they carry the paths the
/// framework reserved — which is exactly what [`EventType::new`] refuses. This
/// is the one way in, and it waives the namespace rule alone: a malformed path
/// is malformed whoever declares it.
///
/// Reachable only through this crate's `__private`, which `nitinol-persistence`
/// re-exports in its own; it is not a user surface.
pub const fn reserved_event_type(path: &'static str) -> &'static EventType {
    EventType::well_formed(path)
}

#[cfg(doctest)]
mod compile_fail_fixtures {
    /// A declaration naming a malformed path is refused while its associated
    /// constant is evaluated. The same declaration with a canonical path
    /// builds:
    ///
    /// ```
    /// use nitinol_contract::EventType;
    ///
    /// struct Declared;
    /// impl Declared {
    ///     const EVENT_TYPE: &'static EventType = EventType::new("a.b");
    /// }
    ///
    /// fn main() {
    ///     let _ = Declared::EVENT_TYPE;
    /// }
    /// ```
    ///
    /// and with consecutive dots it does not:
    ///
    /// ```compile_fail
    /// use nitinol_contract::EventType;
    ///
    /// struct Declared;
    /// impl Declared {
    ///     const EVENT_TYPE: &'static EventType = EventType::new("a..b");
    /// }
    ///
    /// fn main() {
    ///     let _ = Declared::EVENT_TYPE;
    /// }
    /// ```
    ///
    /// nor with a line break after the type name:
    ///
    /// ```compile_fail
    /// use nitinol_contract::EventType;
    ///
    /// struct Declared;
    /// impl Declared {
    ///     const EVENT_TYPE: &'static EventType = EventType::new("shop.order.Placed\r\n");
    /// }
    ///
    /// fn main() {
    ///     let _ = Declared::EVENT_TYPE;
    /// }
    /// ```
    ///
    /// nor with a space inside a segment:
    ///
    /// ```compile_fail
    /// use nitinol_contract::EventType;
    ///
    /// struct Declared;
    /// impl Declared {
    ///     const EVENT_TYPE: &'static EventType = EventType::new("shop. order");
    /// }
    ///
    /// fn main() {
    ///     let _ = Declared::EVENT_TYPE;
    /// }
    /// ```
    ///
    /// nor with a segment led by a digit:
    ///
    /// ```compile_fail
    /// use nitinol_contract::EventType;
    ///
    /// struct Declared;
    /// impl Declared {
    ///     const EVENT_TYPE: &'static EventType = EventType::new("shop.order.1Placed");
    /// }
    ///
    /// fn main() {
    ///     let _ = Declared::EVENT_TYPE;
    /// }
    /// ```
    ///
    /// nor with a path inside the reserved namespace:
    ///
    /// ```compile_fail
    /// use nitinol_contract::EventType;
    ///
    /// struct Declared;
    /// impl Declared {
    ///     const EVENT_TYPE: &'static EventType = EventType::new("nitinol.saga.Outbox");
    /// }
    ///
    /// fn main() {
    ///     let _ = Declared::EVENT_TYPE;
    /// }
    /// ```
    fn a_malformed_declaration_is_refused_at_compile_time() {}
}

#[cfg(test)]
mod reserved_namespace_tests {
    use super::*;

    /// The boundary is a segment boundary, not a string prefix — the one thing
    /// a naive `starts_with` implementation would get wrong, in both
    /// directions.
    #[test]
    fn membership_is_decided_on_segment_boundaries() {
        for inside in ["nitinol", "nitinol.saga", "nitinol.saga.dead_letter"] {
            assert!(
                is_within_reserved_namespace(inside),
                "{inside:?} must be inside the reserved namespace"
            );
        }
        for outside in [
            "nitinolx",
            "nitinol-1",
            "nitinol_saga",
            "my.nitinol",
            "order-7",
            "",
        ] {
            assert!(
                !is_within_reserved_namespace(outside),
                "{outside:?} must not be inside the reserved namespace"
            );
        }
    }
}
