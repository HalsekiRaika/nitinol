use std::marker::PhantomData;

use nitinol_contract::Aggregate;
use nitinol_persistence::provider::Store;
use nitinol_persistence::store::Journal;
use nitinol_persistence::AggregateId;
use nitinol_runtime::IdleTimeout;

use crate::error::MissingSnapshotSlot;
use crate::process::aggregate_process::AggregateProcess;
use crate::process::proxy::AggregateProxy;
use crate::process::recover::{RecoverOn, SnapshotRecovery};
use crate::process::resolve::{Activation, AggregateResolver, ResolveHandle};
use crate::system::{EventSourceSystem, Hosted, Unhosted};

/// Which aggregate to start, and how long its activation may sit idle.
///
/// There is no store, no provider and no persistor here: the system a spawn
/// names is where all of them come from. What the props carry is the identity
/// and the idle timeout, and `H` is whether that system has been named yet —
/// [`Unhosted`] props take one at [`spawn`][AggregateProps::spawn], and props
/// obtained from [`EventSourceSystem::aggregate_props`] are [`Hosted`] and
/// spawn with nothing re-injected.
///
/// Both forms meet on one private path, so the activation they reach, the
/// registry that resolves it and the journal it writes to are the same.
pub struct AggregateProps<A: Aggregate, H = Unhosted> {
    aggregate_id: AggregateId,
    idle_timeout: IdleTimeout,
    host: H,
    /// `A` is named by the type alone — every ingredient an activation needs is
    /// taken from the system at the spawn — so it is carried as a marker.
    _aggregate: PhantomData<fn() -> A>,
}

impl<A: Aggregate> AggregateProps<A, Unhosted> {
    /// Configure an activation of `aggregate_id`.
    ///
    /// The store comes from the system this is spawned on; reaching a second
    /// destination takes a second system over the supplier that holds it.
    pub fn new(aggregate_id: AggregateId) -> Self {
        Self {
            aggregate_id,
            idle_timeout: IdleTimeout::Inherit,
            host: Unhosted,
            _aggregate: PhantomData,
        }
    }

    /// Resolve this aggregate on `system`, activating it if that system has no
    /// activation for it, and return a reference.
    ///
    /// Every ingredient comes from `system`: the journal its supplier
    /// distributes, the registry its node owns, and, for an aggregate whose
    /// [`Recover`](Aggregate::Recover) is [`Latest`](nitinol_contract::Latest),
    /// its one snapshot persistor. This is the resolve
    /// [`EventSourceSystem::spawn_aggregate`] performs, so two spawns of one
    /// identity on one system reach one activation. Spawning a `Latest`
    /// aggregate onto a store with no snapshot slot is a **compile error**:
    ///
    /// ```compile_fail
    /// # use bytes::Bytes;
    /// # use nitinol_eventsource::codec::{Codec, Format, MediaType};
    /// # use nitinol_eventsource::system::EventSourceSystem;
    /// # use nitinol_eventsource::{Aggregate, AggregateProps, Event, Latest, Snapshot, Snapshotable};
    /// # use nitinol_persistence::provider::{CustomStore, PersistenceProvider};
    /// # use nitinol_persistence::store::InMemoryEventStore;
    /// # use nitinol_persistence::{AggregateId, EventType, Family, TypeName};
    /// # use nitinol_runtime::ProcessSystem;
    /// # struct DocCodec;
    /// # #[derive(Clone)] struct Counted;
    /// # impl Format for DocCodec {
    /// #     const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    /// # }
    /// # impl Codec<Counted> for DocCodec {
    /// #     type Error = std::convert::Infallible;
    /// #     fn encode(_: &Counted) -> Result<Bytes, Self::Error> { Ok(Bytes::new()) }
    /// #     fn decode(_: &[u8]) -> Result<Counted, Self::Error> { Ok(Counted) }
    /// # }
    /// # struct Count(u64);
    /// # impl Codec<Count> for DocCodec {
    /// #     type Error = std::convert::Infallible;
    /// #     fn encode(_: &Count) -> Result<Bytes, Self::Error> { Ok(Bytes::new()) }
    /// #     fn decode(_: &[u8]) -> Result<Count, Self::Error> { Ok(Count(0)) }
    /// # }
    /// # impl Snapshot for Count {
    /// #     const SNAPSHOT_TYPE: EventType = EventType::new(Family::new("doc"), TypeName::new("Count"));
    /// #     type Codec = DocCodec;
    /// # }
    /// # impl Event for Counted {
    /// #     const EVENT_TYPE: EventType = EventType::new(Family::new("doc"), TypeName::new("Counted"));
    /// #     type Codec = DocCodec;
    /// # }
    /// # #[derive(Default)] struct Counter { value: u64 }
    /// # impl Aggregate for Counter {
    /// #     type Event = Counted;
    /// #     type Recover = Latest;
    /// #     fn apply(&mut self, _: Counted) { self.value += 1; }
    /// # }
    /// # impl Snapshotable for Counter {
    /// #     type Snapshot = Count;
    /// #     fn capture(&self) -> Count { Count(self.value) }
    /// #     fn recover(snapshot: Count) -> Self { Self { value: snapshot.0 } }
    /// # }
    /// # async fn wiring() {
    /// # let ps = ProcessSystem::new().await;
    /// // no `snapshot` — this store has no snapshot slot
    /// let store = CustomStore::builder().eventstore(InMemoryEventStore::default()).build();
    /// let system = EventSourceSystem::builder(ps)
    ///     .with_persistence(PersistenceProvider::new(store))
    ///     .build().await;
    /// AggregateProps::<Counter>::new(AggregateId::new("counter"))
    ///     .spawn(&system)
    ///     .await;
    /// # }
    /// ```
    pub async fn spawn<St>(self, system: &EventSourceSystem<St>) -> AggregateProxy<A>
    where
        St: Store,
        A::Recover: RecoverOn<A, St>,
    {
        // "Resolve *and activate*" — the caller is promised a running
        // aggregate, whether or not this call is what started it.
        let reference = reference_on::<A, St>(self.aggregate_id, self.idle_timeout, system);
        reference.activate().await;
        reference
    }

    /// Carry `host` as where these props start.
    pub(crate) fn hosted<St>(self, host: EventSourceSystem<St>) -> AggregateProps<A, Hosted<St>> {
        AggregateProps {
            aggregate_id: self.aggregate_id,
            idle_timeout: self.idle_timeout,
            host: Hosted::new(host),
            _aggregate: PhantomData,
        }
    }
}

impl<A: Aggregate, H> AggregateProps<A, H> {
    /// Run every activation these props start under `timeout`, overriding the
    /// system default set by
    /// [`ProcessSystemBuilder::with_default_idle_timeout`](nitinol_runtime::ProcessSystemBuilder::with_default_idle_timeout).
    ///
    /// The resolve that activates a stream first decides the timeout: props
    /// naming another one join that running activation rather than start a
    /// second.
    pub fn with_idle_timeout(mut self, timeout: IdleTimeout) -> Self {
        self.idle_timeout = timeout;
        self
    }
}

impl<A, St> AggregateProps<A, Hosted<St>>
where
    A: Aggregate,
    St: Store,
    A::Recover: RecoverOn<A, St>,
{
    /// Resolve this aggregate on the system these props came from, activating
    /// it if that system has no activation for it, and return a reference.
    ///
    /// Nothing is named here: the process system, the registry, the journal and
    /// the snapshot persistor are all the ones the props were taken from. The
    /// identity they carry is used only if this call is the one that activates
    /// the aggregate, because a second activation of one stream is what the
    /// resolve layer exists to prevent.
    pub async fn spawn(self) -> AggregateProxy<A> {
        let reference = self.into_reference();
        reference.activate().await;
        reference
    }

    /// A reference that resolves this aggregate at dispatch time, activating
    /// nothing yet.
    ///
    /// The synchronous half of the resolve entry points: a caller that cannot
    /// await — a `fold` over a decision, or a saga's delivery addressing a
    /// target it has not yet activated — still gets a reference addressing the
    /// same aggregate every other entry point does.
    pub(crate) fn into_reference(self) -> AggregateProxy<A> {
        reference_on::<A, St>(self.aggregate_id, self.idle_timeout, self.host.system())
    }
}

/// The one road both entry points take.
///
/// Every ingredient an activation runs on is taken from `system` here and
/// nowhere else, so the two spawn forms cannot drift into reaching different
/// stores, different registries or different persistors.
fn reference_on<A, St>(
    aggregate_id: AggregateId,
    idle_timeout: IdleTimeout,
    system: &EventSourceSystem<St>,
) -> AggregateProxy<A>
where
    A: Aggregate,
    St: Store,
    A::Recover: RecoverOn<A, St>,
{
    resolving_reference(
        aggregate_id,
        system.resolve_handle(),
        system.event_store(),
        Ok(<A::Recover as RecoverOn<A, St>>::recovery(system)),
        idle_timeout,
    )
}

/// A reference that resolves `aggregate_id` through `handle`, building each
/// activation over `store` with `recovery` and running it under
/// `idle_timeout` — or answering why none can be built.
///
/// The typed system and the contingent view of it both end here, so a
/// reference taken from either resolves through one registry and builds one
/// kind of activation.
pub(crate) fn resolving_reference<A: Aggregate>(
    aggregate_id: AggregateId,
    handle: ResolveHandle,
    store: Journal,
    recovery: Result<Option<SnapshotRecovery<A>>, MissingSnapshotSlot>,
    idle_timeout: IdleTimeout,
) -> AggregateProxy<A> {
    // The handle carries the system a later re-resolve spawns on, so the
    // activation this reference may start and the one that replaces it are
    // identical.
    let identity = aggregate_id.clone();
    let activation = recovery.map(|recovery| {
        Activation::new(
            move || AggregateProcess {
                state: A::default(),
                aggregate_id: identity.clone(),
                store: store.clone(),
                sequence: 0,
                recovery: recovery.clone(),
            },
            idle_timeout,
        )
    });

    let resolver = AggregateResolver::new(handle, aggregate_id.clone(), activation);
    AggregateProxy::resolved(aggregate_id, resolver)
}
