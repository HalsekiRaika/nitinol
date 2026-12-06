use bytes::Bytes;
use futures_util::TryStreamExt;
use jiff::Timestamp;
use nitinol_persistence::store::Journal;
use nitinol_persistence::{
    AggregateId, AppendingEvent, EventType, Family, LoadQuery, LoadedEvent, MaterializedPath,
    MediaType, PersistedSnapshot, TypeName,
};

/// The event type every fact the suite appends carries.
///
/// The clauses judge numbering and visibility, never routing, so one type for
/// everything is enough — and it keeps a store that filters by event type from
/// changing what any clause reads back.
pub(crate) const FACT: EventType =
    EventType::new(Family::new("occ.conformance"), TypeName::new("Fact"));

/// The content type every fact and snapshot the suite writes states: its
/// payload is bytes the suite tells writes apart by, and no declaration states
/// a format for them.
pub(crate) const RAW_BYTES: MediaType = MediaType::new("application/octet-stream");

/// The revision every fact and snapshot the suite writes states, the first
/// one: nothing has revised its shape.
pub(crate) const FIRST_REVISION: u32 = 1;

/// One event to append, carrying `payload` so a clause can tell which write it
/// is reading back.
pub(crate) fn fact(sequence: u64, payload: &'static [u8]) -> AppendingEvent {
    AppendingEvent {
        sequence,
        event_type: FACT,
        content_type: RAW_BYTES,
        revision: FIRST_REVISION,
        payload: Bytes::from_static(payload),
        occurred_at: Timestamp::now(),
    }
}

/// One snapshot to save, carrying `payload` so a clause can tell which save it
/// is reading back.
///
/// `created_at` is stamped because the type carries it, and no clause judges
/// it: no consumer in the framework reads it, so a backend's precision there is
/// its own business rather than something a third party may rely on.
pub(crate) fn snapshot(
    aggregate_id: &AggregateId,
    sequence: u64,
    payload: &'static [u8],
) -> PersistedSnapshot {
    PersistedSnapshot {
        aggregate_id: aggregate_id.clone(),
        sequence,
        payload: Bytes::from_static(payload),
        created_at: Timestamp::now(),
        snapshot_type: snapshot_type(),
        content_type: RAW_BYTES.as_str().to_owned(),
        revision: FIRST_REVISION,
    }
}

/// The path every snapshot the suite saves states as its type.
pub(crate) fn snapshot_type() -> MaterializedPath {
    EventType::new(Family::new("snap.conformance"), TypeName::new("State")).to_path()
}

/// Everything the store serves for `query`, in the order it served it.
///
/// A store that cannot answer a load at all is not one any clause can judge, so
/// neither panic here names a clause: this is the suite failing to run rather
/// than a contract being broken.
pub(crate) async fn observe(backend: &Journal, query: LoadQuery) -> Vec<LoadedEvent> {
    let stream = backend.load(query).await.unwrap_or_else(|failure| {
        panic!("the suite cannot judge a store that fails a load outright: {failure}")
    });
    stream.try_collect().await.unwrap_or_else(|failure| {
        panic!("the suite cannot judge a store that fails part-way through a stream: {failure}")
    })
}
