use bytes::Bytes;
use jiff::Timestamp;
use nitinol_contract::MaterializedPath;

use crate::id::AggregateId;

/// A snapshot as a snapshot store saves and loads it.
///
/// One struct serves both the save and the load, so what the snapshot states
/// about itself is owned rather than borrowed from a declaration; a snapshot
/// is saved rarely enough that the allocation does not matter.
#[derive(Debug, Clone)]
pub struct PersistedSnapshot {
    /// The aggregate the state belongs to.
    pub aggregate_id: AggregateId,
    /// The position in the aggregate's stream the state was taken at.
    pub sequence: u64,
    /// The encoded state.
    pub payload: Bytes,
    /// When the snapshot was taken.
    pub created_at: Timestamp,
    /// The path of the snapshot value `payload` holds.
    pub snapshot_type: MaterializedPath,
    /// The content type `payload` is written in.
    pub content_type: String,
    /// The revision of the snapshot value's wire shape `payload` is written at.
    pub revision: u32,
}
