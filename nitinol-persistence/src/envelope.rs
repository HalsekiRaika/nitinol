//! What a stored row states about its payload, checked against a declaration
//! before the payload is decoded.
//!
//! A row states the content type its payload is written in and the revision of
//! the declaration's wire shape it is written at. A reader compares both with
//! what the declaration it reads into says, and only a row that agrees is handed
//! to the codec. That comparison is what tells a row of another format, or of
//! another revision, apart from bytes that are simply corrupt.
//!
//! Every reader of a row goes through this module, so the comparison is made
//! one way everywhere: the content type as the exact string the declaration
//! names, with no case folding and parameters included, and then the revision
//! as the exact number.

use nitinol_contract::{Codec, Event, Format, MediaType, Snapshot};

use crate::error::LoadError;
use crate::event::LoadedEvent;
use crate::snapshot::PersistedSnapshot;

/// Checks that `row` states the content type `expected` and the revision
/// `revision`.
///
/// The content type is compared first, so a row differing in both is reported
/// as being of another format.
///
/// # Errors
///
/// [`LoadError::ContentTypeMismatch`] when the row states another content type,
/// and [`LoadError::UnsupportedRevision`] when it states another revision,
/// older or newer.
pub fn verify(row: &LoadedEvent, expected: MediaType, revision: u32) -> Result<(), LoadError> {
    if row.content_type != expected.as_str() {
        return Err(LoadError::ContentTypeMismatch {
            event_type: row.event_type.clone(),
            stream_key: row.stream_key.clone(),
            global_sequence: row.global_sequence,
            stored: row.content_type.clone(),
            expected,
        });
    }
    if row.revision != revision {
        return Err(LoadError::UnsupportedRevision {
            event_type: row.event_type.clone(),
            stream_key: row.stream_key.clone(),
            global_sequence: row.global_sequence,
            stored: row.revision,
            supported: revision,
        });
    }
    Ok(())
}

/// Reads `row` back as `E`: [`verify`] against what `E` declares, then decode
/// through `E::Codec`.
///
/// Whether the row is of `E`'s path is the caller's to have settled; this reads
/// a row already known to be one.
///
/// # Errors
///
/// What [`verify`] returns, without the codec being reached; and
/// [`LoadError::Decode`] when a row that passed cannot be read by `E::Codec`.
pub fn decode_event<E: Event>(row: &LoadedEvent) -> Result<E, LoadError> {
    verify(row, <E::Codec as Format>::CONTENT_TYPE, E::REVISION)?;
    <E::Codec as Codec<E>>::decode(&row.payload).map_err(|source| LoadError::Decode {
        event_type: row.event_type.clone(),
        stream_key: row.stream_key.clone(),
        global_sequence: row.global_sequence,
        source: Box::new(source),
    })
}

/// Whether `snapshot` states the path, the content type and the revision `S`
/// declares.
///
/// A snapshot is a cache of a fold over the events, so one that is not current
/// is not an error: a reader treats it as absent and replays from the events.
pub fn snapshot_is_current<S: Snapshot>(snapshot: &PersistedSnapshot) -> bool {
    snapshot.snapshot_type.matches_type(S::SNAPSHOT_TYPE)
        && snapshot.content_type == <S::Codec as Format>::CONTENT_TYPE.as_str()
        && snapshot.revision == S::REVISION
}
