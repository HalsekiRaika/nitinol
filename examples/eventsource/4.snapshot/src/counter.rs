//! Snapshotable counter aggregate.
//!
//! Implements both `Aggregate` and `Snapshotable`.  The snapshot value is the
//! `u64` counter in a `CounterSnapshot` — trivially captured and restored. The
//! snapshot value declares `Snapshot`, which names the codec it is written in.

use nitinol::eventsource::{Event, Snapshot};
use nitinol_eventsource::{Aggregate, Decider, Decision, Latest, Query, Snapshotable};

use crate::codec::{EventCodec, SnapshotCodec};

#[derive(Clone, Debug, PartialEq, Event)]
#[event(family = "snapshot.counter", codec = EventCodec)]
pub struct Incremented;

#[derive(Default)]
pub struct Counter {
    pub value: u64,
}

impl Aggregate for Counter {
    type Event = Incremented;
    type Recover = Latest;

    fn apply(&mut self, _event: Incremented) {
        self.value += 1;
    }
}

/// The value a counter is checkpointed as.
///
/// It names the snapshot's own format, independent of the one that writes the
/// stream: a restore reaches for this, a replay for `Incremented`'s.
#[derive(Debug, PartialEq, Snapshot)]
#[snapshot(family = "snapshot.counter", codec = SnapshotCodec)]
pub struct CounterSnapshot(pub u64);

impl Snapshotable for Counter {
    type Snapshot = CounterSnapshot;

    fn capture(&self) -> CounterSnapshot {
        CounterSnapshot(self.value)
    }

    fn recover(snapshot: CounterSnapshot) -> Self {
        Self { value: snapshot.0 }
    }
}

pub struct Increment;
pub struct GetCount;

impl Decider<Increment> for Counter {
    /// What this example is about is the state a later activation restores, and
    /// that is read with `GetCount`, so the command itself asks nothing.
    type Output = ();
    type Rejection = std::convert::Infallible;

    fn decide(&self, _cmd: Increment) -> Decision<Incremented, (), Self::Rejection> {
        Decision::persist(vec![Incremented]).output(())
    }
}

impl Query<GetCount> for Counter {
    type Response = u64;
    type Error = std::convert::Infallible;

    fn query(&self, _msg: GetCount) -> Result<u64, Self::Error> {
        Ok(self.value)
    }
}
