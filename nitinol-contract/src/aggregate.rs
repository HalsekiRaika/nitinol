use crate::event::Event;
use crate::recover::Recovery;
use crate::snapshot::Snapshot;

/// Core trait for event-sourced aggregates.
///
/// An aggregate holds domain state and evolves it by applying domain events.
/// It is the central building block of the CQRS and Event Sourcing pattern:
/// commands are decided by the pure, synchronous [`Decider`](crate::Decider)
/// contract defined in this crate, and the events of the resulting
/// [`Decision`](crate::Decision) are applied here to advance the state.
///
/// # Why `apply` is synchronous
///
/// `apply` is a pure state-transition function — it requires no I/O.
/// Making it `async` would force every implementor to interact with an async
/// executor and would significantly complicate derived traits (e.g.
/// [`Snapshotable`]).  Keeping it synchronous also makes event replay
/// deterministic and straightforward to test without a runtime.
///
/// State mutation only happens inside `apply`; a decider receives `&self` and
/// must not mutate state.
///
/// # Examples
///
/// ```rust,no_run
/// use bytes::Bytes;
/// use nitinol_contract::{Aggregate, Codec, Event, EventType, Family, Format, MediaType, Never, TypeName};
///
/// #[derive(Clone)]
/// enum CounterEvent { Incremented }
///
/// struct CounterEventCodec;
/// impl Format for CounterEventCodec {
///     const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
/// }
/// impl Codec<CounterEvent> for CounterEventCodec {
///     type Error = std::convert::Infallible;
///     fn encode(_: &CounterEvent) -> Result<Bytes, Self::Error> { Ok(Bytes::new()) }
///     fn decode(_: &[u8]) -> Result<CounterEvent, Self::Error> { Ok(CounterEvent::Incremented) }
/// }
///
/// impl Event for CounterEvent {
///     const EVENT_TYPE: EventType = EventType::new(Family::new("counter"), TypeName::new("incremented"));
///     type Codec = CounterEventCodec;
/// }
///
/// #[derive(Default)]
/// struct Counter { value: u64 }
///
/// impl Aggregate for Counter {
///     type Event = CounterEvent;
///     type Recover = Never;
///
///     fn apply(&mut self, event: CounterEvent) {
///         match event {
///             CounterEvent::Incremented => self.value += 1,
///         }
///     }
/// }
/// ```
pub trait Aggregate: Default + Send + Sync + 'static {
    /// The event type this aggregate applies.
    type Event: Event;

    /// How this aggregate's state is reproduced before it decides anything:
    /// [`Never`](crate::Never) to replay the whole stream, or
    /// [`Latest`](crate::Latest) to recover from the newest snapshot and replay
    /// only what was written after it.
    ///
    /// Declared by the aggregate rather than at the wiring, because whether a
    /// snapshot exists to recover from is a property of the type — it is the
    /// same type that names the snapshot value.
    /// Stating it twice would leave two places to disagree.
    ///
    /// There is no default. An aggregate says which of the two it is, and
    /// [`Latest`](crate::Latest) is available only where [`Snapshotable`] is
    /// implemented.
    type Recover: Recovery<Self>;

    /// Applies `event` to the aggregate's state.
    fn apply(&mut self, event: Self::Event);
}

/// Enables an aggregate to be checkpointed as a serializable snapshot value.
///
/// `type Snapshot` is the pure domain value captured and recovered. The format
/// it is written in is not named here but by the value type, through
/// [`Snapshot::Codec`]: as for an event, a value and its bytes are one
/// decision, so the declaration sits on the value type. A primitive such as
/// `u64` therefore cannot be a snapshot value directly; wrap it in a type that
/// declares [`Snapshot`].
///
/// # Replay acceleration
///
/// Implementing this says a snapshot *can* be taken and read back. Whether one
/// is reached for at start is [`Aggregate::Recover`]: an aggregate that names
/// [`Latest`](crate::Latest) recovers from the newest snapshot and replays only
/// the events written after it, and one that names [`Never`](crate::Never)
/// replays its stream from the beginning. When no snapshot has been saved yet,
/// a `Latest` aggregate replays from the start too.
///
/// When to capture a snapshot is an application-level decision: this trait
/// only describes how to materialize and recover one. The caller issues saves
///  (typically through the snapshot persistor) at whatever sequence
/// boundary the application chooses.
pub trait Snapshotable: Sized {
    /// The pure domain value that represents a point-in-time snapshot of this
    /// aggregate's state, and that names the codec it is written in.
    type Snapshot: Snapshot;

    /// Capture the current state as a snapshot value.
    fn capture(&self) -> Self::Snapshot;

    /// Recover aggregate state from a snapshot value.
    ///
    /// # Examples
    ///
    /// The name is the vocabulary: an event is *replayed*, a snapshot is
    /// *recovered*. There is no `restore` beside it: a correct implementor
    /// defines this method, and a reference to `<T as Snapshotable>::restore`
    /// does not resolve:
    ///
    /// ```compile_fail
    /// # use bytes::Bytes;
    /// # use nitinol_contract::{Codec, EventType, Family, Format, MediaType, Snapshot, Snapshotable, TypeName};
    /// # struct CountCodec;
    /// # impl Format for CountCodec {
    /// #     const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    /// # }
    /// # impl Codec<Count> for CountCodec {
    /// #     type Error = std::convert::Infallible;
    /// #     fn encode(_: &Count) -> Result<Bytes, Self::Error> { Ok(Bytes::new()) }
    /// #     fn decode(_: &[u8]) -> Result<Count, Self::Error> { Ok(Count(0)) }
    /// # }
    /// # struct Count(u64);
    /// # impl Snapshot for Count {
    /// #     const SNAPSHOT_TYPE: EventType = EventType::new(Family::new("counter"), TypeName::new("Count"));
    /// #     type Codec = CountCodec;
    /// # }
    /// struct Counter {
    ///     value: u64,
    /// }
    ///
    /// impl Snapshotable for Counter {
    ///     type Snapshot = Count;
    ///
    ///     fn capture(&self) -> Count {
    ///         Count(self.value)
    ///     }
    ///
    ///     fn recover(snapshot: Count) -> Self {
    ///         Self { value: snapshot.0 }
    ///     }
    /// }
    ///
    /// let _ = <Counter as Snapshotable>::restore(Count(0));
    /// ```
    fn recover(snapshot: Self::Snapshot) -> Self;
}
