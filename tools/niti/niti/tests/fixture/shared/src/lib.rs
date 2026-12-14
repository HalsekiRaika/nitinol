//! A second member of the fixture workspace: a type another member's
//! declaration names, and a declaration of its own.

use bytes::Bytes;
use nitinol::contract::{Codec, Format, MediaType, Snapshot};

/// A quantity carried by a declaration of the other member.
#[derive(Clone)]
pub struct Amount(pub u64);

/// The balance an account is checkpointed as.
#[derive(Clone, Snapshot)]
#[snapshot(family = "fixture", codec = SharedCodec)]
pub struct Balance(pub u64);

/// The format of this member's declarations.
pub struct SharedCodec;

impl Format for SharedCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/x-niti-shared");
}

impl Codec<Balance> for SharedCodec {
    type Error = std::convert::Infallible;

    fn encode(value: &Balance) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(_payload: &[u8]) -> Result<Balance, Self::Error> {
        Ok(Balance(0))
    }
}
