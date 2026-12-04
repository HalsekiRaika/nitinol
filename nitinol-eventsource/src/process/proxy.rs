use std::sync::{Arc, Mutex};

use nitinol_contract::{Aggregate, Decider, Latest, Query, Snapshotable};
use nitinol_persistence::error::AppendError;
use nitinol_persistence::AggregateId;

use crate::error::{
    AskError, ExecError, MissingSnapshotSlot, PersistError, Retryability, SnapshotSaveError,
    TellError,
};
use crate::process::aggregate_process::{AskCmd, ExecMsg, SnapshotCmd, TellCmd};
use crate::process::resolve::{AggregateResolver, Incarnation};
use crate::retry_policy::RetryPolicy;

/// A reference to an aggregate, addressed by identity rather than by activation.
///
/// - It names the aggregate's stream key, not a process, and finds an
///   activation to carry each dispatch. An activation that stops, including one
///   that lost its stream to another writer, is dropped and the next dispatch
///   resolves the aggregate again, so a reference is safe to keep for as long
///   as the aggregate is meaningful, in a saga's state or a long-lived router.
/// - Nothing a caller can observe says whether a dispatch activated the
///   aggregate or joined a live activation, so code must not depend on it.
/// - It is the only reference type: every entry point, such as
///   [`EventSourceSystem::spawn_aggregate`](crate::system::EventSourceSystem::spawn_aggregate)
///   or [`AggregateProps::spawn`](crate::AggregateProps::spawn), resolves
///   through the node's registry, at most one activation per key on this node.
/// - Across a cluster one aggregate may have more than one activation, and only
///   the event store's OCC decides which writes count; see
///   [`EventSourceSystem`](crate::system::EventSourceSystem) for what that
///   means for side effects.
pub struct AggregateProxy<A: Aggregate> {
    /// The aggregate's stream key — kept here so
    /// [`AggregateTellTarget::aggregate_id`](crate::AggregateTellTarget::aggregate_id)
    /// can answer without resolving anything.
    aggregate_id: AggregateId,
    /// The one [`Resolution`] this reference and its clones answer from.
    ///
    /// Another name for what it reaches rather than a copy of it, so a
    /// reference is shared by cloning it.
    resolution: Resolution<A>,
}

/// One identity's resolver and the activation it last resolved to.
///
/// The cache is an optimisation, not the reference's meaning: emptying it costs
/// a resolve, never a lost dispatch.
///
/// Cheap-clone, and a clone names the same resolver and the same cache: the
/// death one clone of a reference observes is a death every clone is spared
/// dispatching into, which is the whole of what the cache is for.
struct Resolution<A: Aggregate> {
    inner: Arc<ResolutionInner<A>>,
}

struct ResolutionInner<A: Aggregate> {
    resolver: AggregateResolver<A>,
    cached: Mutex<Option<Incarnation<A>>>,
}

impl<A: Aggregate> Clone for Resolution<A> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<A: Aggregate> Resolution<A> {
    fn new(resolver: AggregateResolver<A>) -> Self {
        Self {
            inner: Arc::new(ResolutionInner {
                resolver,
                cached: Mutex::new(None),
            }),
        }
    }

    /// The live activation of this identity, resolving one when the cache is
    /// empty, or why this identity cannot be activated.
    ///
    /// A refusal is not cached: nothing was resolved, and the resolver answers
    /// the same refusal on every call.
    async fn incarnation(&self) -> Result<Incarnation<A>, MissingSnapshotSlot> {
        let hit = self.inner.cached.lock().expect(CACHE_LOCK).clone();
        if let Some(incarnation) = hit {
            return Ok(incarnation);
        }
        // Two dispatches racing here both resolve, and the registry's single
        // flight hands them the same activation.
        let incarnation = self.inner.resolver.resolve().await?;
        *self.inner.cached.lock().expect(CACHE_LOCK) = Some(incarnation.clone());
        Ok(incarnation)
    }

    /// Report `dead` as gone, emptying the cache only while it is still the
    /// activation the cache names.
    fn invalidate(&self, dead: &Incarnation<A>) {
        {
            let mut cached = self.inner.cached.lock().expect(CACHE_LOCK);
            if cached.as_ref().map(|live| live.pid()) == Some(dead.pid()) {
                *cached = None;
            }
        }

        self.inner.resolver.evict(dead.pid());
    }
}

impl<A: Aggregate> Clone for AggregateProxy<A> {
    fn clone(&self) -> Self {
        Self {
            aggregate_id: self.aggregate_id.clone(),
            resolution: self.resolution.clone(),
        }
    }
}

impl<A: Aggregate> AggregateProxy<A> {
    /// A reference that resolves `aggregate_id` through the registry.
    ///
    /// Nothing is activated here; the first dispatch — or an explicit
    /// [`activate`][Self::activate] — does that.
    pub(crate) fn resolved(aggregate_id: AggregateId, resolver: AggregateResolver<A>) -> Self {
        Self {
            aggregate_id,
            resolution: Resolution::new(resolver),
        }
    }

    /// Resolve now, so an entry point that promises a running aggregate returns
    /// with one.
    ///
    /// An identity that cannot be activated returns with nothing started. The
    /// refusal is not lost by being ignored here: the resolver keeps it, and
    /// every dispatch through this reference answers with it.
    pub(crate) async fn activate(&self) {
        let _ = self.incarnation().await;
    }

    /// The aggregate's stream key.
    pub fn aggregate_id(&self) -> &AggregateId {
        &self.aggregate_id
    }

    /// Send a command and wait for the `Output` its decision states.
    ///
    /// # Errors
    ///
    /// - [`AskError::Rejection`] if the decider refuses the command.
    /// - [`AskError::AlreadyCreated`] if a creation collides with an aggregate
    ///   that already exists.
    /// - [`AskError::Persist`] if the facts of the accepted decision cannot be
    ///   encoded or appended to the stream.
    /// - [`AskError::Send`] if no answer comes back from an activation.
    /// - [`AskError::Activation`] if the aggregate recovers from its newest
    ///   snapshot and the system it was resolved on holds no snapshot slot.
    pub async fn ask<C>(
        &self,
        cmd: C,
    ) -> Result<<A as Decider<C>>::Output, AskError<<A as Decider<C>>::Rejection>>
    where
        A: Decider<C>,
        C: Send + Sync + 'static,
        <A as Decider<C>>::Output: Send + 'static,
        <A as Decider<C>>::Rejection: std::error::Error + Send + Sync + 'static,
    {
        let incarnation = self.incarnation().await.map_err(AskError::Activation)?;
        let outcome = incarnation.ask(AskCmd(cmd)).await.map_err(AskError::from);
        if signals_stopped_activation(&outcome) {
            self.invalidate(&incarnation);
        }
        outcome
    }

    /// [`ask`][Self::ask], made again under `policy` while it fails with a
    /// [`Transient`](Retryability::Transient) error.
    ///
    /// `C: Clone` because each attempt sends the command again.
    ///
    /// # Errors
    ///
    /// - A [`Permanent`](Retryability::Permanent) error from
    ///   [`ask`][Self::ask], as soon as an attempt returns it.
    /// - The [`Transient`](Retryability::Transient) error the last attempt
    ///   returned, once [`RetryPolicy::max_attempts`] attempts have failed.
    pub async fn ask_with_retry<C>(
        &self,
        cmd: C,
        policy: &RetryPolicy,
    ) -> Result<<A as Decider<C>>::Output, AskError<<A as Decider<C>>::Rejection>>
    where
        A: Decider<C>,
        C: Clone + Send + Sync + 'static,
        <A as Decider<C>>::Output: Send + 'static,
        <A as Decider<C>>::Rejection: std::error::Error + Send + Sync + 'static,
    {
        let mut attempt = 1;
        loop {
            match self.ask(cmd.clone()).await {
                Err(e)
                    if e.retryability() == Retryability::Transient
                        && attempt < policy.max_attempts() =>
                {
                    attempt += 1;
                    tokio::time::sleep(policy.backoff_before(attempt)).await;
                }
                outcome => return outcome,
            }
        }
    }

    /// Send a command without waiting for a response.
    ///
    /// Commands are processed in FIFO order, ahead of later `exec` calls. The
    /// output is discarded and a refusal goes to the crate's tracing records, so
    /// `Ok(())` means the command was accepted for delivery, not by the aggregate.
    ///
    /// # Errors
    ///
    /// - [`TellError::Send`] if the command cannot be delivered to the
    ///   activation's mailbox.
    /// - [`TellError::Activation`] if the aggregate recovers from its newest
    ///   snapshot and the system it was resolved on holds no snapshot slot.
    pub async fn tell<C>(&self, cmd: C) -> Result<(), TellError>
    where
        A: Decider<C>,
        C: Send + Sync + 'static,
        <A as Decider<C>>::Rejection: std::error::Error + Send + Sync + 'static,
    {
        let incarnation = self.incarnation().await.map_err(TellError::Activation)?;
        let outcome = incarnation
            .tell(TellCmd(cmd))
            .await
            .map_err(TellError::Send);
        if outcome.is_err() {
            self.invalidate(&incarnation);
        }
        outcome
    }

    /// Send a read-only query and wait for the response.
    ///
    /// `exec` does not mutate aggregate state.
    ///
    /// # Errors
    ///
    /// - [`ExecError::Domain`] if the query itself returns an error.
    /// - [`ExecError::Send`] if no answer comes back from an activation.
    /// - [`ExecError::Activation`] if the aggregate recovers from its newest
    ///   snapshot and the system it was resolved on holds no snapshot slot.
    pub async fn exec<M>(
        &self,
        msg: M,
    ) -> Result<<A as Query<M>>::Response, ExecError<<A as Query<M>>::Error>>
    where
        A: Query<M>,
        M: Send + Sync + 'static,
        <A as Query<M>>::Response: Send + 'static,
        <A as Query<M>>::Error: std::error::Error + Send + Sync + 'static,
    {
        let incarnation = self.incarnation().await.map_err(ExecError::Activation)?;
        let outcome = incarnation.ask(ExecMsg(msg)).await.map_err(ExecError::from);
        if matches!(outcome, Err(ExecError::Send(_))) {
            self.invalidate(&incarnation);
        }
        outcome
    }

    /// The activation this dispatch goes to, or why there can be none.
    ///
    /// A refusal goes back to the caller without reaching
    /// [`invalidate`][Self::invalidate]: nothing was activated, so there is no
    /// activation to report as gone.
    async fn incarnation(&self) -> Result<Incarnation<A>, MissingSnapshotSlot> {
        self.resolution.incarnation().await
    }

    /// Treat `dead` as gone, so the next dispatch resolves a live activation.
    ///
    /// Two things count as the invalidation signal: a send that does not reach
    /// its destination, and a non-genesis `SequenceConflict` — an overtaken
    /// writer stops the instant it loses the race, before this call returns, so
    /// waiting for a *later* send to fail against it would cost the very next
    /// dispatch a doomed round-trip. Nothing is retried here — the caller
    /// learns the dispatch failed, and [`AskError::retryability`] tells it that
    /// retrying is worthwhile.
    fn invalidate(&self, dead: &Incarnation<A>) {
        self.resolution.invalidate(dead);
    }
}

impl<A> AggregateProxy<A>
where
    A: Aggregate<Recover = Latest> + Snapshotable,
{
    /// Capture the activation's state as a snapshot and save it at the
    /// sequence the activation is at, answering that sequence.
    ///
    /// The state is captured with [`Snapshotable::capture`], encoded with the
    /// [`Snapshot::Codec`](nitinol_contract::Snapshot::Codec) its snapshot value
    /// names and saved through the system's one persistor, the
    /// one a later activation recovers from. The request goes through the
    /// mailbox like any command, so every command sent before it has been
    /// applied when the state is captured. An activation that has appended
    /// nothing is saved at sequence 0. Only a [`Recover = Latest`](Latest)
    /// aggregate has this method.
    ///
    /// # Errors
    ///
    /// - [`SnapshotSaveError::Encode`] if the snapshot codec cannot write the
    ///   captured state.
    /// - [`SnapshotSaveError::Persist`] if the
    ///   [snapshot persistor](crate::system::EventSourceSystem::snapshot_persistor)
    ///   reports an error: the snapshot store failed to save it, or no answer
    ///   came back from the persistor process
    ///   ([`SnapshotError::Backend`](nitinol_persistence::error::SnapshotError::Backend)).
    /// - [`SnapshotSaveError::Send`] if no answer comes back from an activation.
    /// - [`SnapshotSaveError::Activation`] if the system the aggregate was
    ///   resolved on holds no snapshot slot.
    pub async fn snapshot(&self) -> Result<u64, SnapshotSaveError> {
        let incarnation = self
            .incarnation()
            .await
            .map_err(SnapshotSaveError::Activation)?;
        let outcome = incarnation
            .ask(SnapshotCmd)
            .await
            .map_err(SnapshotSaveError::from);
        if matches!(outcome, Err(SnapshotSaveError::Send(_))) {
            self.invalidate(&incarnation);
        }
        outcome
    }
}

/// Why the incarnation cache lock cannot be poisoned: it guards a `clone` and an
/// assignment, and is never held across an await.
const CACHE_LOCK: &str = "the incarnation cache is never held across an await, so no holder panics";

/// Whether `outcome` means the activation `ask` dispatched to can no longer be
/// reached.
///
/// A `Send` failure is the reactive case: the destination was already gone
/// when the runtime tried to deliver to it. A non-genesis `SequenceConflict`
/// is the proactive case: `AggregateProcess` answers it only after calling
/// `stop_self`, so an `Append(SequenceConflict)` reaching here always
/// names an activation that is on its way out, whether or not its mailbox has
/// closed yet.
///
/// Nothing else qualifies. A backend failure or a codec error says nothing
/// about whether the activation is still alive, and
/// [`AskError::AlreadyCreated`] says the opposite of C-1: the activation
/// recognised the collision and lives on (C-2). Evicting on any of them would
/// cost a resolve nobody asked for and hand the next dispatch a different
/// activation than the one that answered this one.
fn signals_stopped_activation<T, R>(outcome: &Result<T, AskError<R>>) -> bool
where
    R: std::error::Error + Send + Sync + 'static,
{
    matches!(
        outcome,
        Err(AskError::Send(_))
            | Err(AskError::Persist(PersistError::Append(
                AppendError::SequenceConflict(_)
            )))
    )
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use nitinol_contract::{Codec, Format, MediaType, Never};
    use nitinol_persistence::provider::PersistenceProvider;
    use nitinol_persistence::store::InMemoryStore;
    use nitinol_persistence::{EventType, Family, TypeName};
    use nitinol_runtime::ProcessSystem;

    use super::*;
    use crate::process::props::AggregateProps;
    use crate::system::EventSourceSystem;

    struct BumpedCodec;

    impl Format for BumpedCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    }

    impl Codec<Bumped> for BumpedCodec {
        type Error = std::convert::Infallible;

        fn encode(_event: &Bumped) -> Result<Bytes, Self::Error> {
            Ok(Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<Bumped, Self::Error> {
            Ok(Bumped)
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    struct Bumped;

    impl nitinol_contract::Event for Bumped {
        const EVENT_TYPE: EventType =
            EventType::new(Family::new("proxy.pid"), TypeName::new("Bumped"));
        type Codec = BumpedCodec;
    }

    /// Carries no snapshot policy: this test only exercises which activation a
    /// reference resolves to, not recovery.
    #[derive(Default)]
    struct Counted;

    impl Aggregate for Counted {
        type Event = Bumped;
        type Recover = Never;

        fn apply(&mut self, _event: Bumped) {}
    }

    /// Both entry points reach one activation, restated at the layer that owns
    /// the pid.
    ///
    /// A reference does not expose a pid to its caller (see [`AggregateProxy`]),
    /// so
    /// `nitinol-eventsource/tests/props_take_their_stores_from_the_system.rs`
    /// observes the same clause from outside through the store's optimistic
    /// concurrency rule. This module is the one place allowed to look past
    /// that and compare pids directly, because it is where the resolution
    /// cache they come from is defined.
    #[tokio::test]
    async fn both_entry_points_resolve_to_the_same_activation() {
        let system: EventSourceSystem<InMemoryStore> =
            EventSourceSystem::builder(ProcessSystem::new().await)
                .with_persistence(PersistenceProvider::new(InMemoryStore::default()))
                .build()
                .await;
        let id = AggregateId::new("proxy-pid-one-activation");

        let via_props = AggregateProps::<Counted>::new(id.clone())
            .spawn(&system)
            .await;
        let via_system = system.aggregate_props::<Counted>(id).spawn().await;

        assert_eq!(
            via_props
                .incarnation()
                .await
                .expect("a `Never` aggregate is activated on any store")
                .pid(),
            via_system
                .incarnation()
                .await
                .expect("a `Never` aggregate is activated on any store")
                .pid(),
            "the props-first and system-first entry points must resolve the \
             same identity to one activation, not two"
        );
    }
}
