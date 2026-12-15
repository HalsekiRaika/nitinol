//! A unit struct with an explicit family must derive `Event` cleanly and expose
//! the `EVENT_TYPE` const naming the one path its rows carry.
//!
//! `Event` also names the codec that writes the event down, so the attribute
//! carries a `codec = ...` alongside the family and the derive emits the
//! associated type from it.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType};
use nitinol::eventsource::Event;

#[derive(Clone, Event)]
#[event(family = "shop.orders", codec = PlacedCodec)]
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

fn main() {
    let _ = Placed::EVENT_TYPE;
}
