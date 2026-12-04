use bytes::Bytes;

use crate::media_type::MediaType;

/// The content type a format writes its bytes in.
///
/// A property of the format itself rather than of what it writes: one codec
/// type writing several values writes all of them in one content type, so this
/// is stated once per codec type and every [`Codec`] implementation of that
/// type names the same value. Being free of a type parameter is also what lets
/// a declaration of a generic value name its content type from a non-generic
/// item.
///
/// There is no default: a codec says which format it is.
pub trait Format {
    /// The content type of every value this format writes.
    const CONTENT_TYPE: MediaType;
}

/// How a domain value is written to, and read back from, the bytes a store holds.
///
/// Both methods are associated functions (no `&self`) — a codec is a format, not
/// a value, so it is reached through its type and never constructed.
///
/// A codec lives here, alongside [`Event`](crate::Event) and
/// [`Snapshot`](crate::Snapshot), because those traits *name* one:
/// `Event::Codec` says which format writes the event down, and
/// `Snapshot::Codec` says which format writes a snapshot value. Naming a codec
/// is therefore part of defining a domain type, and must be expressible with
/// this crate alone — without the execution machinery, or an async runtime, that
/// later reads the association.
///
/// The framework ships no implementation of this trait: which wire format a
/// domain uses is the domain's decision, and supplying one here would put a
/// serializer in the dependency graph of every crate that merely defines an
/// event.
///
/// # Content type
///
/// The content type is the format's to name, through the [`Format`]
/// supertrait. It is independent of [`Event::REVISION`](crate::Event::REVISION):
/// the revision numbers a declaration's wire shape, and the content type says
/// which format that shape is written in. The schema lock, which is not part
/// of the framework yet, will refuse a change of format under an unchanged
/// revision.
pub trait Codec<T>: Format + Send + Sync + 'static {
    /// The error type produced when encoding or decoding fails.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Encode `value` to raw bytes.
    ///
    /// # Errors
    ///
    /// Returns `Self::Error` if `value` cannot be encoded.
    fn encode(value: &T) -> Result<Bytes, Self::Error>;

    /// Decode a value from raw bytes.
    ///
    /// # Errors
    ///
    /// Returns `Self::Error` if `payload` is not a valid encoding of `T`.
    fn decode(payload: &[u8]) -> Result<T, Self::Error>;
}
