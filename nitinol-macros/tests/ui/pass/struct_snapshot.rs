//! A struct snapshot value derives `Snapshot` with a family and a codec, and
//! exposes the `SNAPSHOT_TYPE` const and the associated `Codec` the attribute
//! named. With `revision` omitted, `REVISION` is the trait's default.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType, Snapshot};

#[derive(Snapshot)]
#[snapshot(family = "shop.order.snapshot", codec = OrderStateCodec)]
struct OrderState(u64);

struct OrderStateCodec;

impl Format for OrderStateCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<OrderState> for OrderStateCodec {
    type Error = std::convert::Infallible;

    fn encode(value: &OrderState) -> Result<Bytes, Self::Error> {
        Ok(Bytes::copy_from_slice(&value.0.to_be_bytes()))
    }

    fn decode(_payload: &[u8]) -> Result<OrderState, Self::Error> {
        Ok(OrderState(0))
    }
}

const _: () = assert!(<OrderState as Snapshot>::REVISION == 1);

fn main() {
    let _ = OrderState::SNAPSHOT_TYPE;
    let _ = <<OrderState as Snapshot>::Codec as Codec<OrderState>>::encode(&OrderState(1));
}
