//! A revision numbers one declaration's wire shapes from 1. `revision = 0` is
//! refused at the attribute, so the error points at the `0` the author wrote
//! rather than at a constant evaluated somewhere in the expansion.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType};
use nitinol::eventsource::Event;

#[derive(Clone, Event)]
#[event(family = "shop.orders", codec = PlacedCodec, revision = 0)]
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
