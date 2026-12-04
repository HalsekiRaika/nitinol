//! A revision is an integer literal. A string is refused at the attribute,
//! rather than parsed or converted.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType};
use nitinol::eventsource::Event;

#[derive(Clone, Event)]
#[event(family = "shop.orders", codec = PlacedCodec, revision = "3")]
struct Placed;

struct PlacedCodec;

impl Format for PlacedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Placed> for PlacedCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Placed) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Placed, Self::Error> {
        Ok(Placed)
    }
}

fn main() {}
