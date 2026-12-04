//! JSON codec for the aggregate-communication example.

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use nitinol_eventsource::codec::{Codec, Format, MediaType};

pub struct JsonCodec;

impl Format for JsonCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/json");
}

impl<E> Codec<E> for JsonCodec
where
    E: Serialize + for<'de> Deserialize<'de>,
{
    type Error = serde_json::Error;

    fn encode(event: &E) -> Result<Bytes, Self::Error> {
        serde_json::to_vec(event).map(Bytes::from)
    }

    fn decode(payload: &[u8]) -> Result<E, Self::Error> {
        serde_json::from_slice(payload)
    }
}
