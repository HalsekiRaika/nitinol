//! The saga instance manager: the source partitions in front of every instance
//! of a saga type.
//!
//! The manager is the machine that interprets [`Saga::correlate`] at runtime.
//! Its source partitions are the only readers of the declared sources, so an
//! observed record is decoded once per partition no matter how many instances
//! the correlation fans out to, and each partition owns its source's offset
//! for the instances that fall in it — which makes "do not move past a record
//! that is not settled" a partition decision rather than an instance one.
//!
//! Each partition of each declared source resumes from the higher of the
//! source's floor and the offset it recorded, so a restart reads on from where
//! the last one settled instead of reading the source again from its floor.
//! The offset is a cache of what the journal already says: an instance drops
//! every record its own stream names as consumed, so an offset lost or carried
//! backwards costs a re-read and never a second decision.
//!
//! The declared sources stay independent of one another, and so do the
//! partitions of one: an offset each, no order between them, and a stalled
//! partition holding up nothing but itself.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::num::NonZeroUsize;
use std::sync::Arc;

use nitinol_eventsource::system::ContingentSystem;
use nitinol_persistence::store::Journal;
use nitinol_runtime::ident::Pid;
use nitinol_runtime::process::{Process, ProcessContext, ProcessProxy, Receive, Terminated};
use nitinol_runtime::{Failure, IdleTimeout, TerminatedReason};

use crate::delivery::SagaDeliveryId;
use crate::error::SagaUpstreamHandlerError;
use crate::id::SagaId;
use crate::process::instance::{SagaInstanceSpec, SagaProducer, ScheduleDelivery};
use crate::process::manager_offsets::SagaManagerOffsets;
use crate::process::saga_process::{
    FireScheduled, SagaProcess, UpstreamMessage, UpstreamSettlement,
};
use crate::process::source_partition::{SagaSourcePartition, UpstreamSource};
use crate::saga::Saga;
use crate::scheduler::SchedulerProxy;

pub(crate) struct SagaManagerProcess<S: Saga> {
    pub(crate) store: Journal,
    pub(crate) producer: SagaProducer<S>,
    /// The system this manager was wired from.
    ///
    /// Handed to every instance it spawns, so an instance reaches the host's
    /// resources without a reference to the system being captured outside the
    /// spawn.
    pub(crate) host: ContingentSystem,
    /// The declared sources, each read by one partition per partition of the
    /// host, shared by every instance of that partition.
    ///
    /// Each partition resumes from the higher of the floor its
    /// [`Subscription`](crate::Subscription) named and the offset it recorded —
    /// no instance's consumed position speaks for either. An instance with a
    /// pending deadline and nothing new upstream is brought back by the
    /// deadline index, not by reading the source again.
    pub(crate) upstream: Vec<UpstreamSource<S::Subscribe>>,
    /// The saga-offset slot every source partition records its progress in —
    /// the system's, the one the delivery host records in.
    pub(crate) offsets: SagaManagerOffsets,
    /// How many partitions each source is read by: the count the delivery
    /// host and the deadline index are spread over too.
    pub(crate) partitions: NonZeroUsize,
    /// The delivery host's identifier, which the source partitions' offsets are
    /// filed under too.
    pub(crate) host_id: SagaDeliveryId,
    /// Passivation window handed to every instance this manager spawns.
    pub(crate) instance_idle_timeout: IdleTimeout,
    /// The resident timer core handed to every instance this manager spawns,
    /// resolved at the manager's spawn boundary from the saga's own alphabet —
    /// which is the whole of a saga's deadline wiring, however many instances
    /// the correlation fans out to.
    pub(crate) scheduler: Option<SchedulerProxy>,
    /// The instances currently resident, keyed by the id `Saga::correlate`
    /// named.  An id absent here is not an id that never existed — it is one
    /// with no *running* process, which is why a miss replays rather than
    /// starts from scratch.
    pub(crate) instances: HashMap<SagaId, ProcessProxy<SagaProcess<S>>>,
    /// The source partitions `on_start` spawned and watches, so their end is
    /// told apart from an instance's.
    pub(crate) source_partitions: HashSet<Pid>,
}

impl<S: Saga> SagaManagerProcess<S> {
    /// The running instance for `saga_id`, spawning it as a child first when
    /// none is resident.
    ///
    /// A freshly spawned instance replays its own stream in `on_start`, which
    /// the runtime completes before any message reaches its mailbox — so the
    /// event that caused the spawn is delivered to restored state.
    ///
    /// A hit in `instances` is returned without a liveness check: the id's
    /// `Terminated` notification may still be queued behind the message this
    /// call is serving.  A caller that needs the proxy to actually be alive
    /// must treat a `tell` / `ask` failure as "stale, not just unreachable" —
    /// evict it from `instances` and call this again — the way
    /// `Receive<DeliverScheduled>::recv` does.
    async fn instance(
        &mut self,
        saga_id: SagaId,
        ctx: &mut ProcessContext<Self>,
    ) -> ProcessProxy<SagaProcess<S>> {
        if let Some(proxy) = self.instances.get(&saga_id) {
            return proxy.clone();
        }

        let props = SagaInstanceSpec::<S> {
            saga_id: saga_id.clone(),
            store: self.store.clone(),
            producer: Arc::clone(&self.producer),
            host: self.host.clone(),
            scheduler: self.scheduler.clone(),
            // A deadline this instance registers outlives it: the firing is
            // addressed here, with the instance's id, so a deadline reached
            // after passivation brings the instance back instead of landing in
            // a stopped process.
            delivery: ScheduleDelivery::through(ctx.self_proxy().clone()),
        }
        .into_props()
        .with_idle_timeout(self.instance_idle_timeout);

        let proxy: ProcessProxy<SagaProcess<S>> = ctx.spawn_child(props).await;
        // `spawn_child` registers only the hierarchy watch, which never reaches
        // `on_terminated`; without this explicit watch a passivated instance
        // would linger in the registry as a proxy to a dead process.
        ctx.watch(proxy.pid()).await;
        self.instances.insert(saga_id, proxy.clone());
        proxy
    }
}

impl<S: Saga> Process for SagaManagerProcess<S> {
    async fn on_start(&mut self, ctx: &mut ProcessContext<Self>) {
        // Every partition there is. This range is the one place a host that
        // took only some of the partitions would name its share.
        let owned = 0..self.partitions.get();
        // One reader per declared source and partition, each from its own
        // offset, so a partition whose record is stalled holds up only itself.
        for source in &self.upstream {
            for partition in owned.clone() {
                let props = SagaSourcePartition::new(
                    source.clone(),
                    partition,
                    self.partitions,
                    &self.host_id,
                    self.store.clone(),
                    self.offsets.clone(),
                    ctx.self_proxy().clone(),
                )
                .into_props();
                let partition = ctx.spawn_child(props).await;
                // `spawn_child` registers only the hierarchy watch, which never
                // reaches `on_terminated`, where a partition's panic is seen.
                ctx.watch(partition.pid()).await;
                self.source_partitions.insert(partition.pid());
            }
        }
    }

    /// A source partition that panicked ends this manager as corrupt.
    ///
    /// A panic in a reader is a bug: running on with one partition's records
    /// silently unread is worse than ending the manager where it can be seen.
    /// A corrupt failure ends the manager even under `Resume`, and the runtime
    /// stops the remaining partitions and instances with it.
    ///
    /// `NotFound` says only that the partition had already ended when its watch
    /// was registered; why it ended arrives in a separate notification, in no
    /// guaranteed order. The partition is therefore kept until a notification
    /// that carries the reason.
    async fn on_terminated(&mut self, terminated: Terminated, ctx: &mut ProcessContext<Self>) {
        match classify_partition_notice(&mut self.source_partitions, terminated) {
            PartitionNotice::Panicked => {
                ctx.fail(Failure::Corrupt {
                    source: "a source partition of this manager panicked".into(),
                });
                return;
            }
            PartitionNotice::Pending | PartitionNotice::Ended => return,
            PartitionNotice::NotAPartition => {}
        }
        // However an instance stopped — passivated by its idle timeout, or
        // stopped by its own handler-failure supervision — it must leave the
        // registry, so the next event for that correlation id spawns a replayed
        // successor instead of being delivered into a dead process.
        self.instances
            .retain(|_, proxy| proxy.pid() != terminated.who);
    }
}

/// What a termination notice says about this manager's source partitions.
#[derive(Debug, PartialEq, Eq)]
enum PartitionNotice {
    /// Not a source partition: an instance, which the registry accounts for.
    NotAPartition,
    /// A partition that had already ended when its watch was registered. Why it
    /// ended is carried by another notification, in no guaranteed order, so the
    /// partition stays known until that one arrives.
    Pending,
    /// A partition that ended without panicking.
    Ended,
    /// A partition that panicked.
    Panicked,
}

fn classify_partition_notice(
    partitions: &mut HashSet<Pid>,
    terminated: Terminated,
) -> PartitionNotice {
    if !partitions.contains(&terminated.who) {
        return PartitionNotice::NotAPartition;
    }
    match terminated.why {
        TerminatedReason::NotFound => PartitionNotice::Pending,
        TerminatedReason::Poisoned => {
            partitions.remove(&terminated.who);
            PartitionNotice::Panicked
        }
        _ => {
            partitions.remove(&terminated.who);
            PartitionNotice::Ended
        }
    }
}

impl<S: Saga> Receive<UpstreamMessage<S::Subscribe>> for SagaManagerProcess<S> {
    /// The addressed instance's answer, handed back to the partition that read
    /// the record so it decides how far its offset may move.
    type Response = UpstreamSettlement;
    /// Returning `Err` keeps the source partition (via `ask()`) from reading
    /// past the record, so a record the addressed instance could not answer for
    /// is redelivered rather than skipped.
    type Error = SagaUpstreamHandlerError;

    async fn recv(
        &mut self,
        msg: UpstreamMessage<S::Subscribe>,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<UpstreamSettlement, SagaUpstreamHandlerError> {
        let instance = self.instance(msg.saga_id.clone(), ctx).await;
        instance.ask(msg).await.map_err(|e| {
            tracing::warn!(
                error = %e,
                "saga manager: instance did not settle the observed record; \
                 holding that source partition so it is redelivered"
            );
            SagaUpstreamHandlerError
        })
    }
}

/// Ask for one of this manager's instances to be resident.
///
/// Sent by the deadline index when a deadline the journal holds for `saga_id`
/// falls due. It carries no firing: an instance brought back replays its own
/// stream, re-arms the deadline on the resident scheduler, and the scheduler's
/// firing reaches it through [`DeliverScheduled`] — the one road a deadline
/// takes to `handle`.
pub(crate) struct ActivateInstance {
    pub(crate) saga_id: SagaId,
}

impl<S: Saga> Receive<ActivateInstance> for SagaManagerProcess<S> {
    type Response = ();
    /// One instance that cannot be brought back must not put the manager that
    /// fronts every other one through supervision.
    type Error = Infallible;

    /// Activation on miss, and nothing for a resident instance.
    ///
    /// A stale proxy is not evicted here, unlike [`DeliverScheduled`]: nothing
    /// is handed to it, so nothing is lost by its being stale, and the index
    /// asks again until the journal settles the deadline — by when the
    /// instance's `Terminated` has cleared it from the registry and the request
    /// spawns a successor.
    async fn recv(
        &mut self,
        msg: ActivateInstance,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<(), Infallible> {
        self.instance(msg.saga_id, ctx).await;
        Ok(())
    }
}

/// A deadline's firing addressed to one of this manager's instances.
///
/// What the resident scheduler holds for such a deadline is this manager and
/// the instance's [`SagaId`] — never a proxy to the incarnation that
/// registered it, which may have been passivated long before the deadline was
/// reached.
pub(crate) struct DeliverScheduled {
    pub(crate) saga_id: SagaId,
    pub(crate) fire: FireScheduled,
}

impl<S: Saga> Receive<DeliverScheduled> for SagaManagerProcess<S> {
    type Response = ();
    /// A firing the instance could not be handed is reported, not raised: the
    /// deadline of one instance must not put a manager that fronts every other
    /// one through supervision.
    type Error = Infallible;

    async fn recv(
        &mut self,
        msg: DeliverScheduled,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<(), Infallible> {
        // Activation on miss: an instance that is no longer resident is
        // spawned and replays its own stream before the firing reaches it, so
        // what handles the firing is the saga's restored state rather than a
        // fresh one.
        let instance = self.instance(msg.saga_id.clone(), ctx).await;
        if instance.tell(msg.fire.clone()).await.is_err() {
            // `tell` fails only when the mailbox is closed, which means the
            // proxy `instance()` returned was already stale: its incarnation
            // had stopped, but this manager had not yet processed the
            // `Terminated` that would have dropped it from `instances` (read
            // and act happen on this same mailbox, but the watch notification
            // is a separate message that can still be queued behind this
            // one). Evicting it and re-running activation on miss matters
            // here specifically because this is the only delivery attempt —
            // the scheduler already removed the due entry with `take_due()`.
            self.instances.remove(&msg.saga_id);
            let revived = self.instance(msg.saga_id, ctx).await;
            if let Err(e) = revived.tell(msg.fire).await {
                tracing::warn!(
                    error = %e,
                    "saga manager: the restored instance did not accept a timer firing; \
                     the unfired schedule marker on its stream re-arms it on the next activation"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use nitinol_runtime::{ProcessSystem, Props};

    struct Idle;

    impl Process for Idle {}

    async fn two_pids() -> (Pid, Pid) {
        let ps = ProcessSystem::new().await;
        let first = ps
            .spawn(Props::new(|| Idle).with_idle_timeout(IdleTimeout::Persistent))
            .await
            .pid();
        let second = ps
            .spawn(Props::new(|| Idle).with_idle_timeout(IdleTimeout::Persistent))
            .await
            .pid();
        (first, second)
    }

    fn notice(who: Pid, why: TerminatedReason) -> Terminated {
        Terminated { who, why }
    }

    #[tokio::test]
    async fn a_panic_is_seen_when_not_found_arrived_first() {
        // Given: a partition whose watch was registered after it had ended
        let (partition, _) = two_pids().await;
        let mut partitions = HashSet::from([partition]);

        // When: `NotFound` arrives before the notification that carries why
        let first = classify_partition_notice(
            &mut partitions,
            notice(partition, TerminatedReason::NotFound),
        );
        let second = classify_partition_notice(
            &mut partitions,
            notice(partition, TerminatedReason::Poisoned),
        );

        // Then: the panic is still told apart from an instance's end
        assert_eq!(first, PartitionNotice::Pending);
        assert_eq!(second, PartitionNotice::Panicked);
    }

    #[tokio::test]
    async fn a_panic_is_seen_when_it_arrived_first() {
        let (partition, _) = two_pids().await;
        let mut partitions = HashSet::from([partition]);

        let first = classify_partition_notice(
            &mut partitions,
            notice(partition, TerminatedReason::Poisoned),
        );

        assert_eq!(first, PartitionNotice::Panicked);
    }

    #[tokio::test]
    async fn a_partition_that_stopped_is_not_a_panic() {
        let (partition, _) = two_pids().await;
        let mut partitions = HashSet::from([partition]);

        let ended = classify_partition_notice(
            &mut partitions,
            notice(partition, TerminatedReason::Stopped),
        );

        assert_eq!(ended, PartitionNotice::Ended);
        assert!(partitions.is_empty());
    }

    #[tokio::test]
    async fn an_instance_is_not_a_partition() {
        let (partition, instance) = two_pids().await;
        let mut partitions = HashSet::from([partition]);

        let outcome = classify_partition_notice(
            &mut partitions,
            notice(instance, TerminatedReason::Poisoned),
        );

        assert_eq!(outcome, PartitionNotice::NotAPartition);
        assert!(partitions.contains(&partition));
    }
}
