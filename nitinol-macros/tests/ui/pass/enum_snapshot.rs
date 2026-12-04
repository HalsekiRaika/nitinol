//! An enum snapshot value derives `Snapshot`, named after the enum, and takes a
//! `revision` beside its family and codec.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType, Snapshot};

#[derive(Snapshot)]
#[snapshot(family = "shop.order.snapshot", codec = OrderPhaseCodec, revision = 2)]
enum OrderPhase {
    Open,
    Closed { at: u64 },
}

struct OrderPhaseCodec;

impl Format for OrderPhaseCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<OrderPhase> for OrderPhaseCodec {
    type Error = std::convert::Infallible;

    fn encode(_value: &OrderPhase) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<OrderPhase, Self::Error> {
        Ok(OrderPhase::Open)
    }
}

const _: () = assert!(<OrderPhase as Snapshot>::REVISION == 2);

fn main() {
    let _ = OrderPhase::SNAPSHOT_TYPE;
    let _ = OrderPhase::Closed { at: 0 };
}
