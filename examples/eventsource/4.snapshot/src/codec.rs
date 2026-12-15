//! Codecs for the snapshot example.
//!
//! - `EventCodec`: pass-through codec for `Incremented` (no payload needed)
//! - `SnapshotCodec`: big-endian u64 encoding for the counter snapshot
//!
//! The two are independent, and each is named where the value it writes is
//! defined: `Incremented` names `EventCodec` through `#[event(codec = ..)]`,
//! and `CounterSnapshot` names `SnapshotCodec` through
//! `#[snapshot(codec = ..)]`.

use bytes::Bytes;

use nitinol_eventsource::codec::{Codec, Format, MediaType};

use crate::counter::{CounterSnapshot, Incremented};

/// Pass-through codec: `Incremented` carries no data, so encode/decode are no-ops.
pub struct EventCodec;

impl Format for EventCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Incremented> for EventCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Incremented) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Incremented, Self::Error> {
        Ok(Incremented)
    }
}

/// Big-endian u64 codec for counter snapshots.
pub struct SnapshotCodec;

#[derive(Debug, thiserror::Error)]
#[error("snapshot payload must be 8 bytes, got {0}")]
pub struct SnapshotDecodeError(usize);

impl Format for SnapshotCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<CounterSnapshot> for SnapshotCodec {
    type Error = SnapshotDecodeError;

    fn encode(value: &CounterSnapshot) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(payload: &[u8]) -> Result<CounterSnapshot, Self::Error> {
        payload
            .try_into()
            .map(u64::from_be_bytes)
            .map(CounterSnapshot)
            .map_err(|_| SnapshotDecodeError(payload.len()))
    }
}
