//! Resolving an aggregate identifier to a live activation.
//!
//! # The resolve contract
//!
//! The clauses below are the contract of this layer — what a caller may rely on,
//! as opposed to the incidental behaviour of the registry underneath.  Each
//! clause carries a stable label (`R-1` … `R-5`) shared with the executable
//! record named beneath it.
//!
//! The labels are local to this module and to the records it names.  Code
//! elsewhere states what it needs in its own words, or links here, so that
//! changing a clause does not leave stale restatements of it scattered across
//! the crate.
//!
//! # R-1: at most one activation per key, per node
//!
//! Within one node, concurrent resolves of the same key cause at most one spawn,
//! and every caller receives the same reference.  Two activations of one stream
//! is a violation of this clause, not a race the layer tolerates.
//!
//! The table's lock is held only to read or replace a slot, never across the
//! spawn — which replays the aggregate's stream and is unbounded in time.  A
//! spawn abandoned before it completes must therefore release its waiters and
//! free the key: a placeholder nobody is left to fulfil would park every later
//! resolve of that aggregate for good, which is a worse failure than the
//! abandoned spawn that caused it.
//!
//! Fixed by `concurrent_resolve_produces_a_single_writer` in
//! `nitinol-eventsource/tests/aggregate_resolve.rs`.  The cleanup half is fixed
//! by `an_abandoned_activation_releases_its_waiters_and_frees_the_key` and
//! `withdrawing_leaves_a_later_activation_of_the_same_key_alone` in this
//! module's own `tests`.
//!
//! # R-2: single activation cluster-wide is not a contract
//!
//! Across a cluster there is **no** at-most-one guarantee.  Single activation
//! cluster-wide is a placement goal and a convergence property, not a safety
//! contract — duplicate activations of one aggregate are a normal occurrence.
//! Safety rests entirely on the event store's optimistic concurrency contract,
//! which rejects any append derived from a state the stream has already moved
//! past; see [`EventStore::append`](nitinol_persistence::store::EventStore::append).
//!
//! Two consequences for code written against this layer:
//!
//! * **Never rely on single activation.** Anything whose correctness needs "only
//!   one of these exists" must be arbitrated by the store, not by this registry.
//! * **Store-external side effects are not at-most-once.**  A bare
//!   [`tell`](crate::AggregateProxy::tell) escapes the store's arbitration, so a
//!   duplicate activation can perform it twice.  A side effect that must be
//!   cluster-safe belongs behind a persisted record — the events of a
//!   [`Decision`](crate::Decision), or a saga's own decision carried by a
//!   delivery host — whose own stream OCC decides whether it happened at all.
//!
//! Putting the side effect behind a saga's decision is what the second bullet
//! recommends, and it is worth being precise about what that buys: the decision
//! is durable before anything is carried out, and what carries it is a separate
//! consumer of that stream whose progress is a checkpoint.  Delivery is
//! therefore at-least-once, with no mode to pick: the window between a delivery
//! and the checkpoint behind it is what a repeat comes out of.  That contract —
//! where at-least-once comes from, what a held partition means, and which
//! failures are the framework's to retry as opposed to the domain's to observe
//! — is stated once, on `nitinol_saga::SagaDeliveryProps`, and a receiver that
//! must not carry an operation out twice is the one that has to recognise the
//! repeat.
//!
//! This clause is why that matters at all.  With duplicate activations a normal
//! occurrence, a saga instance can be activated on two nodes, lose the append
//! race on one, and be re-activated and replayed — so the replay window this
//! clause makes routine is also what raises how often an upstream record is
//! handled again.  The saga's own consumed positions are what stop a second
//! decision coming out of that, and the receiver's idempotency is what stops a
//! second delivery of the first one mattering.
//!
//! Not fixed by a test: this clause is the *absence* of a guarantee, and a node
//! cannot exhibit the cluster-wide behaviour it declines to promise.  What is
//! fixed is the store-side arbitration it defers to, in
//! `nitinol-persistence/tests/event_store_occ.rs`.
//!
//! # R-3: resolve does not report which happened
//!
//! Nothing a caller can observe — return value, error variant or timing —
//! distinguishes "this call activated the aggregate" from "this call joined a
//! live activation".  Resolve is an idempotent map from identifier to reference.
//! The distinction stops being expressible the moment an activation may be
//! remote, so no part of the surface exposes it.
//!
//! Fixed by `second_spawn_aggregate_addresses_the_same_aggregate`,
//! `aggregate_props_spawn_addresses_the_same_aggregate` and
//! `aggregate_props_for_a_recovering_aggregate_addresses_the_same_aggregate` in
//! `nitinol-eventsource/tests/aggregate_resolve.rs`, and by
//! `synchronously_built_reference_addresses_the_same_aggregate` in
//! `nitinol-eventsource/tests/aggregate_proxy_sync_entry.rs`.
//!
//! # R-4: spawning and resolving are different layers
//!
//! Get-or-activate lives here, in `nitinol-eventsource`.  It is not folded into
//! [`ProcessSystem::spawn`](nitinol_runtime::ProcessSystem::spawn), which stays
//! an explicit lifecycle call: two spawns of one declaration are two processes,
//! and naming one that is already taken does not turn the second spawn into a
//! lookup of the first — it still starts its own independent process, and the
//! name's alias silently comes to point at the newer one.  Mixing get-or-activate
//! into `spawn` would make starting a lifecycle indistinguishable from resolving
//! an identity and would silently change what every existing `spawn` caller gets.
//!
//! The split is between the two layers rather than between two kinds of props:
//! every aggregate entry point resolves, whether the props were taken from an
//! [`EventSourceSystem`](crate::system::EventSourceSystem) or built directly
//! and spawned on one. There is no entry point that starts a lifecycle of an
//! aggregate and stays pinned to it, because a second activation of one stream
//! is what R-1 exists to prevent.
//!
//! Fixed by `spawn_starts_a_new_process_for_every_call` and
//! `spawn_under_a_taken_name_still_starts_a_new_process` in
//! `nitinol-runtime/tests/spawn_identity.rs`.
//!
//! # R-5: a reference outlives the activation it reached
//!
//! A reference may cache the activation it resolved, but it treats that
//! activation's death as an invalidation signal and resolves again on the next
//! dispatch — including when the death was a writer stopping after losing its
//! stream.  A reference is therefore valid for as long as the aggregate is
//! meaningful, not for as long as one process lives.
//!
//! The error handed to the caller distinguishes retry-worthiness by type: losing
//! a stream or dispatching to an activation on its way out is transient, while a
//! decider's refusal of a command is permanent and will refuse again.
//!
//! Fixed by `reference_survives_the_death_of_its_activation` in
//! `nitinol-eventsource/tests/aggregate_resolve.rs`, and — for the transient /
//! permanent split — by `sequence_conflict_is_transient`,
//! `dispatch_to_a_stopped_activation_is_transient` and
//! `decider_rejection_is_permanent` in
//! `nitinol-eventsource/tests/aggregate_error_retryability.rs`.

use std::any::{Any, TypeId};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use nitinol_contract::Aggregate;
use nitinol_persistence::AggregateId;
use nitinol_runtime::ident::Pid;
use nitinol_runtime::process::ProcessProxy;
use nitinol_runtime::{IdleTimeout, ProcessSystem, Props, SupervisionStrategy};
use tokio::sync::watch;

use crate::error::MissingSnapshotSlot;
use crate::process::aggregate_process::AggregateProcess;

/// A handle to one activation of an aggregate.
///
/// This is what the public [`AggregateProxy`](crate::AggregateProxy) used to be.
/// It is not public: a handle to a single activation is invalidated
/// by that activation's death, which is exactly the property the identity-based
/// reference above it exists to hide.
pub(crate) type Incarnation<A> = ProcessProxy<AggregateProcess<A>>;

/// Builds the process one activation runs, and names the idle timeout it runs
/// under.
///
/// Held rather than consumed, because a reference outlives the activation it
/// resolved and must be able to start another one (R-5).
pub(crate) struct Activation<A: Aggregate> {
    make: Arc<dyn Fn() -> AggregateProcess<A> + Send + Sync>,
    idle_timeout: IdleTimeout,
}

impl<A: Aggregate> Clone for Activation<A> {
    fn clone(&self) -> Self {
        Self {
            make: Arc::clone(&self.make),
            idle_timeout: self.idle_timeout,
        }
    }
}

impl<A: Aggregate> Activation<A> {
    pub(crate) fn new(
        make: impl Fn() -> AggregateProcess<A> + Send + Sync + 'static,
        idle_timeout: IdleTimeout,
    ) -> Self {
        Self {
            make: Arc::new(make),
            idle_timeout,
        }
    }
}

/// The runtime declaration every activation of an aggregate is spawned under.
///
/// The sole owner of that declaration, idle timeout included, so that the
/// reference which re-resolves after a death — a passivation among them —
/// starts an activation identical to the one an explicit spawn starts.
///
/// # Why `Resume` rather than the runtime's default `Stop`
///
/// An aggregate names its own fatal conditions and signals them itself:
/// `stop_self` on an overtaken append (C-1) and on a replay it could not finish.
/// Every other outcome a handler reports as an error — a refused command, a
/// creation that collided, a store that would not answer — leaves the state
/// exactly as it was and says nothing about whether this activation can carry
/// the next command.  Terminating on those would let one command's verdict take
/// down every command after it, and would make a business rule indistinguishable
/// from a lost stream.
pub(crate) fn activation_props<A: Aggregate>(
    activation: Activation<A>,
) -> Props<AggregateProcess<A>> {
    let Activation { make, idle_timeout } = activation;
    Props::new(move || make())
        .with_supervision_strategy(SupervisionStrategy::Resume)
        .with_idle_timeout(idle_timeout)
}

/// The identity a reference resolves by: the aggregate type and its stream key.
///
/// Per-activation wiring (which store, which snapshot persistor) is absent.
/// Identity decides *which aggregate*, and the first resolve of a key is
/// what activates it — a later resolve naming different wiring joins the running
/// activation rather than starting a second one, because two activations of one
/// stream is the state R-1 exists to prevent.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct ResolveKey {
    kind: TypeId,
    id: AggregateId,
}

impl ResolveKey {
    pub(crate) fn new<A: Aggregate>(id: AggregateId) -> Self {
        Self {
            kind: TypeId::of::<A>(),
            id,
        }
    }
}

/// What the table needs of an activation whose aggregate type it has forgotten:
/// the pid it is evicted by, and the typed handle a resolve is answered with.
///
/// [`Any`] is reached only through
/// [`as_any`][ErasedIncarnation::as_any] and only to recover the one type the
/// key already names, so the table cannot hold something no key accounts for.
///
/// `Box` with a `clone_box` rather than an `Arc`: an [`Incarnation`] is a
/// process handle and already cheap to clone, so sharing one behind a second
/// handle would name the same channels twice over.
trait ErasedIncarnation: Send + Sync {
    fn pid(&self) -> Pid;
    fn as_any(&self) -> &dyn Any;
    fn clone_box(&self) -> Box<dyn ErasedIncarnation>;
}

impl<A: Aggregate> ErasedIncarnation for Incarnation<A> {
    fn pid(&self) -> Pid {
        ProcessProxy::pid(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn clone_box(&self) -> Box<dyn ErasedIncarnation> {
        Box::new(self.clone())
    }
}

/// A resolved activation, type-erased so one table holds every aggregate type.
struct Resident {
    incarnation: Box<dyn ErasedIncarnation>,
}

impl Clone for Resident {
    fn clone(&self) -> Self {
        Self {
            incarnation: self.incarnation.clone_box(),
        }
    }
}

impl Resident {
    fn of<A: Aggregate>(incarnation: &Incarnation<A>) -> Self {
        Self {
            incarnation: Box::new(incarnation.clone()),
        }
    }

    fn pid(&self) -> Pid {
        self.incarnation.pid()
    }

    fn downcast<A: Aggregate>(&self) -> Incarnation<A> {
        self.incarnation
            .as_any()
            .downcast_ref::<Incarnation<A>>()
            .expect("a key carries the aggregate's TypeId, so its resident is that aggregate's")
            .clone()
    }
}

/// What a key holds while, and after, it is being activated.
enum Slot {
    /// A spawn is in flight; the receiver is published to when it lands.
    Pending(watch::Receiver<Option<Resident>>),
    Ready(Resident),
}

/// The node's aggregate activations, one entry per resolved identity.
///
/// The lock is held only to read or replace a slot — never across the spawn,
/// which replays the aggregate's stream and is unbounded in time.  That is what
/// the [`Slot::Pending`] placeholder buys: latecomers find the key taken and
/// wait on the winner's result instead of racing it (R-1).
///
/// A clone is another name for the one table, so the system, every clone of it,
/// every contingent system taken from it, each [`ResolveHandle`] and each
/// in-flight [`Activating`] hold this by value rather than sharing one through a
/// holder of their own.  Two tables over one node would be two writers per key,
/// which is the state R-1 exists to prevent.
#[derive(Clone)]
pub(crate) struct AggregateRegistry {
    slots: Arc<Mutex<HashMap<ResolveKey, Slot>>>,
}

impl AggregateRegistry {
    pub(crate) fn new() -> Self {
        Self {
            slots: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<ResolveKey, Slot>> {
        self.slots
            .lock()
            .expect("the activation table is never held across an await, so no holder can panic")
    }

    /// Take the key: join what is there, or claim the right to activate it.
    fn claim(&self, key: &ResolveKey) -> Claim {
        let mut slots = self.slots();
        match slots.entry(key.clone()) {
            Entry::Occupied(entry) => match entry.get() {
                Slot::Ready(resident) => Claim::Resident(resident.clone()),
                Slot::Pending(pending) => Claim::Awaiting(pending.clone()),
            },
            Entry::Vacant(entry) => {
                let (publish, pending) = watch::channel(None);
                entry.insert(Slot::Pending(pending));
                Claim::Activate(Activating {
                    registry: self.clone(),
                    key: key.clone(),
                    publish,
                    settled: false,
                })
            }
        }
    }

    fn publish(&self, key: &ResolveKey, resident: Resident) {
        self.slots().insert(key.clone(), Slot::Ready(resident));
    }

    /// Drop a placeholder whose activation never completed.
    fn withdraw(&self, key: &ResolveKey) {
        let mut slots = self.slots();
        if matches!(slots.get(key), Some(Slot::Pending(_))) {
            slots.remove(key);
        }
    }

    /// Drop `pid` from `key`, leaving a later resolve to activate the aggregate
    /// again.
    ///
    /// Matching on the pid is what keeps a slow caller holding a dead reference
    /// from evicting the activation that replaced it.
    fn evict(&self, key: &ResolveKey, pid: Pid) {
        let mut slots = self.slots();
        if matches!(slots.get(key), Some(Slot::Ready(resident)) if resident.pid() == pid) {
            slots.remove(key);
        }
    }
}

/// The outcome of taking a key.
enum Claim {
    Resident(Resident),
    Awaiting(watch::Receiver<Option<Resident>>),
    Activate(Activating),
}

/// The right — and the obligation — to activate one key.
///
/// Whoever holds this owns the key's placeholder.  Dropping it without
/// completing removes the placeholder, so a resolve abandoned mid-spawn (a
/// cancelled task, a timed-out caller) can never leave waiters parked on a
/// promise nobody will keep. It is `Drop` rather than a lifecycle hook because
/// it is a scope guard one caller owns outright, and withdrawing the entry is
/// synchronous.
struct Activating {
    registry: AggregateRegistry,
    key: ResolveKey,
    publish: watch::Sender<Option<Resident>>,
    settled: bool,
}

impl Activating {
    fn settle(mut self, resident: Resident) {
        // Table first, then the waiters: a caller woken by the send must not be
        // able to look the key up and still find it pending.
        self.registry.publish(&self.key, resident.clone());
        // No waiters is the common case, and not a failure.
        let _ = self.publish.send(Some(resident));
        self.settled = true;
    }
}

impl Drop for Activating {
    fn drop(&mut self) {
        if !self.settled {
            self.registry.withdraw(&self.key);
        }
    }
}

/// The system-side wiring a reference needs to resolve itself later.
#[derive(Clone)]
pub(crate) struct ResolveHandle {
    registry: AggregateRegistry,
    /// Held because activation happens at dispatch time, long after the entry
    /// point that produced the reference has returned.  A [`ProcessSystem`] is
    /// itself a handle to one instance, so holding it here shares the caller's
    /// system rather than duplicating it.
    system: ProcessSystem,
}

impl ResolveHandle {
    pub(crate) fn new(registry: AggregateRegistry, system: ProcessSystem) -> Self {
        Self { registry, system }
    }
}

/// Resolves one aggregate identity to a live activation, over and over.
pub(crate) struct AggregateResolver<A: Aggregate> {
    handle: ResolveHandle,
    key: ResolveKey,
    /// How an activation is built, or why none can be on this system.
    ///
    /// The refusal is kept rather than reported once, because the deployment
    /// it describes does not change: every resolve through this identity
    /// answers it again.
    activation: Result<Activation<A>, MissingSnapshotSlot>,
}

impl<A: Aggregate> Clone for AggregateResolver<A> {
    fn clone(&self) -> Self {
        Self {
            handle: self.handle.clone(),
            key: self.key.clone(),
            activation: self.activation.clone(),
        }
    }
}

impl<A: Aggregate> AggregateResolver<A> {
    pub(crate) fn new(
        handle: ResolveHandle,
        id: AggregateId,
        activation: Result<Activation<A>, MissingSnapshotSlot>,
    ) -> Self {
        Self {
            handle,
            key: ResolveKey::new::<A>(id),
            activation,
        }
    }

    /// The live activation of this identity, starting one if there is none,
    /// or why this identity cannot be activated here.
    ///
    /// A refusal is answered before the key is claimed. Claiming it would
    /// leave a placeholder for an activation nobody can start, and joining an
    /// activation another reference started would hand this one an aggregate
    /// its own wiring cannot recover.
    pub(crate) async fn resolve(&self) -> Result<Incarnation<A>, MissingSnapshotSlot> {
        let activation = self.activation.as_ref().map_err(|missing| *missing)?;
        loop {
            match self.handle.registry.claim(&self.key) {
                Claim::Resident(resident) => return Ok(resident.downcast::<A>()),
                Claim::Awaiting(pending) => {
                    if let Some(resident) = await_resident(pending).await {
                        return Ok(resident.downcast::<A>());
                    }
                    // The winner was dropped mid-spawn and took its placeholder
                    // with it; race for the key again rather than wait forever.
                }
                Claim::Activate(claim) => {
                    let incarnation = self.activate(activation).await;
                    claim.settle(Resident::of(&incarnation));
                    return Ok(incarnation);
                }
            }
        }
    }

    async fn activate(&self, activation: &Activation<A>) -> Incarnation<A> {
        self.handle
            .system
            .spawn(activation_props(activation.clone()))
            .await
    }

    /// Report `pid` as no longer serving this identity.
    pub(crate) fn evict(&self, pid: Pid) {
        self.handle.registry.evict(&self.key, pid);
    }
}

/// The activation a placeholder resolves to, or `None` if its owner vanished.
async fn await_resident(mut pending: watch::Receiver<Option<Resident>>) -> Option<Resident> {
    loop {
        // Read and release before awaiting: the borrow guard is not held across
        // the suspension point.
        let published = pending.borrow().clone();
        if published.is_some() {
            return published;
        }
        pending.changed().await.ok()?;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The key under test.  Nothing here ever publishes a resident, so which
    /// aggregate type the `TypeId` names does not matter.
    fn key() -> ResolveKey {
        ResolveKey {
            kind: TypeId::of::<()>(),
            id: AggregateId::new("abandoned"),
        }
    }

    /// The cleanup half of R-1: an activation abandoned before it completes must
    /// release its waiters and leave the key free.
    ///
    /// A resolve can be dropped mid-spawn — a cancelled task, a caller that
    /// stopped waiting — and the placeholder it installed would otherwise stay in
    /// the table for good, parking every later resolve of that aggregate on a
    /// promise nobody is left to keep.  A permanently unreachable aggregate is a
    /// worse failure than the abandoned spawn that caused it.
    #[tokio::test]
    async fn an_abandoned_activation_releases_its_waiters_and_frees_the_key() {
        // Given: one caller holds the key, and another is waiting on it
        let registry = AggregateRegistry::new();
        let Claim::Activate(claim) = registry.claim(&key()) else {
            panic!("the first claim on an empty table must be the right to activate");
        };
        let Claim::Awaiting(waiting) = registry.claim(&key()) else {
            panic!("a claim on a key already being activated must wait for it");
        };

        // When: the holder goes away without activating anything
        drop(claim);

        // Then
        let published = tokio::time::timeout(Duration::from_secs(5), await_resident(waiting))
            .await
            .expect("a waiter must not stay parked on an abandoned activation");
        assert!(
            published.is_none(),
            "an abandoned activation has no result to hand out"
        );
        assert!(
            matches!(registry.claim(&key()), Claim::Activate(_)),
            "the abandoned key must be free for the next caller to activate"
        );
    }

    /// A placeholder is withdrawn only by the caller that installed it.
    ///
    /// Without that, an abandoned resolve arriving late would drop the
    /// placeholder of the activation that had since replaced it, and two callers
    /// would go on to activate the same aggregate twice.
    #[tokio::test]
    async fn withdrawing_leaves_a_later_activation_of_the_same_key_alone() {
        // Given: the key was claimed, abandoned, and claimed again
        let registry = AggregateRegistry::new();
        let Claim::Activate(first) = registry.claim(&key()) else {
            panic!("the first claim on an empty table must be the right to activate");
        };
        drop(first);
        let Claim::Activate(second) = registry.claim(&key()) else {
            panic!("the abandoned key must be claimable again");
        };

        // When / Then: the key is held by the second claim, not free
        assert!(
            matches!(registry.claim(&key()), Claim::Awaiting(_)),
            "a third caller must wait for the second claim rather than activate in parallel"
        );

        drop(second);
    }
}
