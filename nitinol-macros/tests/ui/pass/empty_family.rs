//! An explicitly empty family (`family = ""`) is a valid, intentional value —
//! it must compile, mirroring a hand-written path of the type name alone.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType};
use nitinol::eventsource::Event;

#[derive(Clone, Event)]
#[event(family = "", codec = IncrementedCodec)]
struct Incremented;

struct IncrementedCodec;

impl Format for IncrementedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Incremented> for IncrementedCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Incremented) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Incremented, Self::Error> {
        Ok(Incremented)
    }
}

fn main() {
    let _ = Incremented::EVENT_TYPE;
}
