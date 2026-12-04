// `Counter` is `Snapshotable`, so the only bound it misses is `Recover =
// Latest`: that is the one reason `snapshot()` may be unavailable here.

use bytes::Bytes;
use nitinol_eventsource::codec::{Codec, Format, MediaType};
use nitinol_eventsource::{Aggregate, AggregateProxy, Event, Never, Snapshot, Snapshotable};
use nitinol_persistence::{EventType, Family, TypeName};

#[derive(Clone)]
struct Incremented;

struct UnitCodec;

impl Format for UnitCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Incremented> for UnitCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Incremented) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Incremented, Self::Error> {
        Ok(Incremented)
    }
}

impl Codec<CounterSnapshot> for UnitCodec {
    type Error = std::convert::Infallible;

    fn encode(value: &CounterSnapshot) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(_payload: &[u8]) -> Result<CounterSnapshot, Self::Error> {
        Ok(CounterSnapshot(0))
    }
}

impl Event for Incremented {
    const EVENT_TYPE: EventType =
        EventType::new(Family::new("ui.snapshot"), TypeName::new("Incremented"));
    type Codec = UnitCodec;
}

#[derive(Default)]
struct Counter {
    value: u64,
}

impl Aggregate for Counter {
    type Event = Incremented;
    type Recover = Never;

    fn apply(&mut self, _event: Incremented) {
        self.value += 1;
    }
}

struct CounterSnapshot(u64);

impl Snapshot for CounterSnapshot {
    const SNAPSHOT_TYPE: EventType = EventType::new(
        Family::new("ui.snapshot"),
        TypeName::new("CounterSnapshot"),
    );
    type Codec = UnitCodec;
}

impl Snapshotable for Counter {
    type Snapshot = CounterSnapshot;

    fn capture(&self) -> CounterSnapshot {
        CounterSnapshot(self.value)
    }

    fn recover(snapshot: CounterSnapshot) -> Self {
        Self { value: snapshot.0 }
    }
}

async fn save(proxy: AggregateProxy<Counter>) {
    let _ = proxy.snapshot().await;
}

fn main() {
    let _ = save;
}
