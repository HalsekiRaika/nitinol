use crate::codec::Codec;
use crate::event_type::EventType;

/// A snapshot value: what an aggregate is checkpointed as.
///
/// A snapshot is declared the way an [`Event`](crate::Event) is. It is written
/// down under one path, at one revision of its wire shape, in the format its
/// codec names, and the declaration sits on the value type because a value and
/// its bytes are one decision.
pub trait Snapshot: Sized + Send + Sync + 'static {
    /// The one identity every stored snapshot of this value carries.
    ///
    /// The same grammar as an event's path, and the `nitinol` reserved
    /// namespace is refused the same way.
    const SNAPSHOT_TYPE: &'static EventType;

    /// The number of this declaration's wire shape.
    ///
    /// Numbered as [`Event::REVISION`](crate::Event::REVISION) is: from 1, and
    /// raised only on an incompatible change.
    const REVISION: u32 = 1;

    /// The codec that writes this snapshot value down and reads it back.
    ///
    /// Independent of the codec of the aggregate's events: a snapshot is a
    /// different value in a different format, and an activation that recovers
    /// from one reaches for this type rather than for the one that reads the
    /// stream.
    type Codec: Codec<Self>;
}
