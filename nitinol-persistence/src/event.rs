use bytes::Bytes;
use jiff::Timestamp;
use nitinol_contract::{Event, EventType, Format, MaterializedPath, MediaType};

/// Append only. Does not carry `global_sequence` because it is assigned by the DB.
///
/// The stream key is supplied by [`crate::store::EventStore::append`]'s `key`
/// parameter; carrying it on the event itself would be a redundant second
/// source of truth.
#[derive(Debug, Clone)]
pub struct AppendingEvent {
    /// The event's position in its stream; a stream's first event is `1`.
    pub sequence: u64,
    /// The type the event is stored as.
    pub event_type: &'static EventType,
    /// The content type `payload` is written in.
    pub content_type: MediaType,
    /// The revision of the declaration's wire shape `payload` is written at.
    pub revision: u32,
    /// The encoded event.
    pub payload: Bytes,
    /// When the event occurred.
    pub occurred_at: Timestamp,
}

impl AppendingEvent {
    /// A row of `E`, stating the path, content type and revision `E` declares.
    ///
    /// `payload` is expected to be what `E::Codec` wrote; the row states that
    /// codec's content type, so a reader can tell which format to read it with.
    pub fn of<E: Event>(sequence: u64, payload: Bytes, occurred_at: Timestamp) -> Self {
        Self {
            sequence,
            event_type: E::EVENT_TYPE,
            content_type: <E::Codec as Format>::CONTENT_TYPE,
            revision: E::REVISION,
            payload,
            occurred_at,
        }
    }
}

/// For loading. Includes `global_sequence`.
#[derive(Debug, Clone)]
pub struct LoadedEvent {
    /// The stream key under which this event was appended.  The same physical
    /// store may host aggregate streams and saga streams side by side, so the
    /// key is kept as a `String` rather than a typed `AggregateId`.
    pub stream_key: String,
    /// The event's position in its stream.
    pub sequence: u64,
    /// The event's position across the whole store.
    pub global_sequence: u64,
    /// The path the row carries: the type it was stored as, written down as
    /// its canonical path, whether or not this binary declares that type.
    pub event_type: MaterializedPath,
    /// The content type the row states its payload is written in.
    ///
    /// A `String` rather than a [`MediaType`] because a `MediaType` holds a
    /// `&'static str` and so cannot be built from a value read out of storage.
    pub content_type: String,
    /// The revision of the declaration's wire shape the row states its payload
    /// is written at.
    pub revision: u32,
    /// The encoded event.
    pub payload: Bytes,
    /// When the event occurred.
    pub occurred_at: Timestamp,
}
