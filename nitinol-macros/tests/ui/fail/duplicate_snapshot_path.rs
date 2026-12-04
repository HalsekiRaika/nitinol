//! One snapshot path, claimed by two declarations of one crate.
//!
//! Both types below are written down as `collision.snapshot.Duplicate`; the
//! module a type is defined in is no part of its identity. The derive names a
//! snapshot declaration with a symbol taken from its path, so the second of
//! these is a symbol already defined.

mod first {
    use bytes::Bytes;
    use nitinol::contract::{Codec, Format, MediaType, Snapshot};

    #[derive(Snapshot)]
    #[snapshot(family = "collision.snapshot", codec = DuplicateCodec)]
    pub struct Duplicate;

    pub struct DuplicateCodec;

    impl Format for DuplicateCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    }

    impl Codec<Duplicate> for DuplicateCodec {
        type Error = std::convert::Infallible;

        fn encode(_value: &Duplicate) -> Result<Bytes, Self::Error> {
            Ok(Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<Duplicate, Self::Error> {
            Ok(Duplicate)
        }
    }
}

mod second {
    use bytes::Bytes;
    use nitinol::contract::{Codec, Format, MediaType, Snapshot};

    #[derive(Snapshot)]
    #[snapshot(family = "collision.snapshot", codec = DuplicateCodec)]
    pub struct Duplicate;

    pub struct DuplicateCodec;

    impl Format for DuplicateCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    }

    impl Codec<Duplicate> for DuplicateCodec {
        type Error = std::convert::Infallible;

        fn encode(_value: &Duplicate) -> Result<Bytes, Self::Error> {
            Ok(Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<Duplicate, Self::Error> {
            Ok(Duplicate)
        }
    }
}

fn main() {
    use nitinol::contract::Snapshot;

    let _ = first::Duplicate::SNAPSHOT_TYPE;
    let _ = second::Duplicate::SNAPSHOT_TYPE;
}
