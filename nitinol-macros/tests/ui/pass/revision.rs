//! `#[event(revision = N)]` names the revision of a declaration's wire shape.
//! A struct and an enum both take it, beside `family` and `codec`, and the
//! derived `REVISION` is the number named.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType};
use nitinol::eventsource::Event;

#[derive(Clone, Event)]
#[event(family = "shop.orders", codec = RevisedCodec, revision = 3)]
struct Placed;

#[derive(Clone, Event)]
#[event(family = "shop.orders", codec = RevisedCodec, revision = 3)]
enum Settled {
    Paid,
    Refunded,
}

struct RevisedCodec;

impl Format for RevisedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Placed> for RevisedCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Placed) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Placed, Self::Error> {
        Ok(Placed)
    }
}

impl Codec<Settled> for RevisedCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Settled) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Settled, Self::Error> {
        Ok(Settled::Paid)
    }
}

const _: () = assert!(<Placed as Event>::REVISION == 3);
const _: () = assert!(<Settled as Event>::REVISION == 3);

fn main() {
    let _ = Settled::Paid;
    let _ = Settled::Refunded;
}
