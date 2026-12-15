//! The declarations the integration tests run `niti shape dump` against.
//!
//! The tests edit a copy of these sources and compare the documents written
//! before and after the edit.

use bytes::Bytes;
use nitinol::contract::{Codec, Event, EventType, Format, MediaType};

pub mod account;
pub mod wire;

/// A declaration with an explicit revision, a field of a type the other
/// member of this workspace defines, and a field of a type from outside it.
#[derive(Clone)]
pub struct LedgerMoved {
    pub amount: niti_fixture_shared::Amount,
    pub memo: Option<u64>,
}

impl Event for LedgerMoved {
    const EVENT_TYPE: &'static EventType = EventType::new("fixture.ledger.moved");
    const REVISION: u32 = 2;

    type Codec = TextCodec;
}

/// A generic declaration.
#[derive(Clone, Event)]
#[event(family = "fixture", codec = FixtureCodec)]
pub struct Envelope<T: Clone + Send + Sync + 'static> {
    pub body: T,
}

/// The format most of this crate's declarations are written in.
pub struct FixtureCodec;

impl Format for FixtureCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/x-niti-fixture");
}

impl<T: Send + Sync + 'static> Codec<T> for FixtureCodec {
    type Error = Undecodable;

    fn encode(_value: &T) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<T, Self::Error> {
        Err(Undecodable)
    }
}

/// A second format, so that each declaration's content type is seen to come
/// from its own codec.
pub struct TextCodec;

impl Format for TextCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("text/plain");
}

impl Codec<LedgerMoved> for TextCodec {
    type Error = Undecodable;

    fn encode(_value: &LedgerMoved) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<LedgerMoved, Self::Error> {
        Err(Undecodable)
    }
}

/// The fixture's codecs never read anything back.
#[derive(Debug)]
pub struct Undecodable;

impl std::fmt::Display for Undecodable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the fixture codecs do not decode")
    }
}

impl std::error::Error for Undecodable {}
