//! What it costs to bring an aggregate back out of Postgres, and for an
//! `ExactlyOnce` projection to catch up with a stream held there.
//!
//! The numbers here are a baseline rather than a target, and they belong to the
//! database they were taken against, the same as the store benchmarks in
//! `postgres.rs`. Where the database comes from and the schema a run writes in
//! are stated once, in `common/postgres.rs`.
//!
//! # The two ways an aggregate comes back, against a database
//!
//! `postgres_activation/replay/N` reads a whole stream of N rows back, and
//! `postgres_activation/snapshot/N` reads a snapshot taken at N and replays
//! nothing after it. They are the in-memory `activation` benchmarks of
//! `nitinol-eventsource` carried over to this backend, window for window, so
//! that what a snapshot saves is read where the rows have to be fetched and
//! decoded rather than handed over from memory.
//!
//! # What an `ExactlyOnce` projection pays for a catch-up
//!
//! `postgres_projection/exactly_once/N` starts a projector carrying a
//! `TxProvider` over the run's pool and waits until it has settled all N
//! records of a stream written before it existed. The projector settles what
//! one read of the journal returned as one batch: the framework begins one
//! transaction, hands it to `project` for every record of the batch, saves the
//! offset in it once and commits once. The projector names no batch limit, and
//! both lengths measured are within the default one, so each catch-up is one
//! read and one batch: the number is one transaction — its `begin`, N runs of
//! `project` inside it, one offset save and one commit.
//!
//! The read model is a counter in memory rather than a table. A table would put
//! N more statements inside that transaction and not one more commit, and what
//! is being measured is the boundary the framework draws, not the statements a
//! particular read model issues inside it.
//!
//! The projector names no poll interval, so it polls at the framework's
//! default. That cadence is not in the window: a poller reads as soon as it
//! starts, and that read asks for up to the default batch limit, which holds
//! the whole stream, so a projector that applies every record without failing
//! never waits for a second turn.
//!
//! The window closes when the batch's offset save and commit have returned:
//! the iteration waits until `project` has run for the last record, then until
//! the `TxProvider` has seen a commit return `Ok` after that `project`. So the
//! window holds the read, the batch's `begin`, the N runs of `project`, the one
//! offset save and the one commit. That the commit left the offset at the
//! stream's length is checked against the offset store after the window has
//! closed.
//!
//! # What stays behind between iterations
//!
//! A live aggregate cannot be stopped from outside it, so every activation
//! iteration leaves one idle activation on the process system the group
//! shares; the group's `sample_size` and `measurement_time` are what bound how
//! many. The activations only read, so the rows they read are the seeded ones
//! and no more.
//!
//! A projector can be stopped, and each iteration stops the one it started and
//! waits until it is gone before the next one begins, so no iteration shares
//! the pool with the tail of the one before it. Each iteration's projection
//! has an identifier of its own and leaves its offset row behind: one row per
//! iteration in a table no projector reads twice.
//!
//! # How long a run takes
//!
//! The projection group takes about 13 s on the machine `BENCHMARKS.md`
//! records, which is the measurement time its lengths are given below plus
//! warm-up: a catch-up is one commit rather than one per record, so an
//! iteration takes about 18 ms and criterion fills that time with many of
//! them. The activations together take seconds.
//!
//! Run with
//! `DATABASE_URL=postgres://postgres:postgres@localhost:5432/postgres cargo bench -p nitinol-sqlx --bench postgres_system`.

#[path = "common/postgres.rs"]
mod postgres;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use criterion::{BenchmarkId, Criterion, SamplingMode, Throughput};
use jiff::Timestamp;
use linkme::distributed_slice;
use nitinol_eventsource::codec::{Codec, Format, MediaType};
use nitinol_eventsource::system::EventSourceSystem;
use nitinol_eventsource::{
    Aggregate, Event, Latest, Never, ProjectionContext, ProjectionId, Projector, ProjectorHandle,
    Query, Snapshot, Snapshotable, TxProvider,
};
use nitinol_persistence::provider::{
    PersistenceProvider, ProjectionOffsetSlot, SnapshotSlot, Store,
};
use nitinol_persistence::store::{OffsetScope, OffsetStore};
use nitinol_persistence::{
    AggregateId, AppendingEvent, EventRegistryEntry, EventType, Family, PersistedSnapshot,
    TypeName, EVENT_REGISTRY,
};
use nitinol_runtime::ProcessSystem;
use nitinol_sqlx::PostgresStore;
use postgres::BenchDatabase;
use sqlx::{PgPool, PgTransaction};
use tokio::runtime::Runtime;
use tokio::sync::Notify;
use tokio::time::error::Elapsed;

const ACTIVATED: [u64; 4] = [1, 100, 1_000, 10_000];

/// Each stream length with the measurement time its projection benchmark is
/// given. A catch-up is one transaction, its one commit included, which puts an
/// iteration at about 18 ms at either length on the machine `BENCHMARKS.md`
/// records, so these hold tens and hundreds of iterations. Criterion's flat
/// sampling takes ten samples of at least one iteration regardless.
const PROJECTED: [(u64, Duration); 2] = [
    (100, Duration::from_secs(2)),
    (1_000, Duration::from_secs(10)),
];

/// Short, for the reason the crate-level note gives: the activation benchmarks
/// leave an idle activation behind per iteration, and warm-up iterations are
/// iterations.
const WARM_UP: Duration = Duration::from_millis(300);

const ACTIVATION_MEASUREMENT: Duration = Duration::from_secs(1);

/// How long an iteration waits for its projector to apply the last record, and
/// then again for the commit that settles it. Far past what a catch-up of the
/// longest stream takes, its commit included, so that only a catch-up that is
/// not going to finish trips it rather than a slow one.
const CATCHUP_DEADLINE: Duration = Duration::from_secs(120);

/// How long a stopped projector has to end.
const STOP_DEADLINE: Duration = Duration::from_secs(30);

/// Fixed rather than read off the clock, so two runs seed the same rows.
const SEEDED_AT_MICROSECOND: i64 = 1_700_000_000_123_456;

/// Each iteration needs an identifier of its own: a projection's applied
/// position is kept under it, and an identifier used twice would have the
/// second iteration start where the first finished and count nothing.
static PROJECTIONS: AtomicU64 = AtomicU64::new(0);

const INCREMENTED: EventType = EventType::new(
    Family::new("bench.sqlx.system"),
    TypeName::new("Incremented"),
);

const OCTETS: MediaType = MediaType::new("application/octet-stream");

/// What makes `INCREMENTED` restorable: a store serves the event types its
/// binary linked, so one a benchmark appends is declared to the collection the
/// same way a domain event is.
#[distributed_slice(EVENT_REGISTRY)]
static INCREMENTED_ENTRY: EventRegistryEntry = EventRegistryEntry::event(
    concat!(module_path!(), "::INCREMENTED"),
    INCREMENTED,
    1,
    OCTETS,
);

#[derive(Clone)]
struct Incremented;

impl Event for Incremented {
    const EVENT_TYPE: EventType = INCREMENTED;

    type Codec = CountCodec;
}

/// The one event this file writes carries nothing, so its codec writes nothing.
///
/// A payload would put serialization in numbers that are about activation and
/// the transaction boundary.
struct CountCodec;

impl Format for CountCodec {
    const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
}

impl Codec<Incremented> for CountCodec {
    type Error = std::convert::Infallible;

    fn encode(_event: &Incremented) -> Result<Bytes, Self::Error> {
        Ok(Bytes::new())
    }

    fn decode(_payload: &[u8]) -> Result<Incremented, Self::Error> {
        Ok(Incremented)
    }
}

/// What a `SnapshotCounter` is captured as: its count, written by `CountCodec`.
struct CountSnapshot(u64);

impl Snapshot for CountSnapshot {
    const SNAPSHOT_TYPE: EventType = EventType::new(
        Family::new("bench.sqlx.system.snapshot"),
        TypeName::new("CountSnapshot"),
    );

    type Codec = CountCodec;
}

#[derive(Debug, thiserror::Error)]
#[error("a snapshot of a counter is 8 bytes, got {0}")]
struct CountDecodeError(usize);

impl Codec<CountSnapshot> for CountCodec {
    type Error = CountDecodeError;

    fn encode(value: &CountSnapshot) -> Result<Bytes, Self::Error> {
        Ok(Bytes::from(value.0.to_be_bytes().to_vec()))
    }

    fn decode(payload: &[u8]) -> Result<CountSnapshot, Self::Error> {
        payload
            .try_into()
            .map(u64::from_be_bytes)
            .map(CountSnapshot)
            .map_err(|_| CountDecodeError(payload.len()))
    }
}

/// The aggregate that comes back by replaying everything.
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

/// The aggregate that comes back from the newest snapshot, then replays what
/// followed it.
#[derive(Default)]
struct SnapshotCounter {
    value: u64,
}

impl Aggregate for SnapshotCounter {
    type Event = Incremented;
    type Recover = Latest;

    fn apply(&mut self, _event: Incremented) {
        self.value += 1;
    }
}

impl Snapshotable for SnapshotCounter {
    type Snapshot = CountSnapshot;

    fn capture(&self) -> CountSnapshot {
        CountSnapshot(self.value)
    }

    fn recover(snapshot: CountSnapshot) -> Self {
        Self { value: snapshot.0 }
    }
}

/// How far the activation got, which is what says it recovered at all.
struct GetCount;

impl Query<GetCount> for Counter {
    type Response = u64;
    type Error = std::convert::Infallible;

    fn query(&self, _msg: GetCount) -> Result<u64, Self::Error> {
        Ok(self.value)
    }
}

impl Query<GetCount> for SnapshotCounter {
    type Response = u64;
    type Error = std::convert::Infallible;

    fn query(&self, _msg: GetCount) -> Result<u64, Self::Error> {
        Ok(self.value)
    }
}

/// A projection whose read model is how many records it has applied.
///
/// It is handed the framework's transaction and writes nothing in it, for the
/// reason the crate-level note gives.
///
/// Before it counts a record it notes in `commits_seen` how many commits
/// `committed` had by then. A batch commits after every `project` of it, so
/// once the last record is counted, a commit past that number is the one that
/// settled the batch holding it — however many batches came before.
struct CountingProjector {
    applied: Arc<AtomicU64>,
    reached: Arc<Notify>,
    committed: Arc<AtomicU64>,
    commits_seen: Arc<AtomicU64>,
}

#[async_trait]
impl Projector<Incremented, PgTransaction<'static>> for CountingProjector {
    type Error = std::convert::Infallible;

    async fn project(
        &mut self,
        _event: Incremented,
        _ctx: &mut ProjectionContext<'_, PgTransaction<'static>>,
    ) -> Result<(), Self::Error> {
        self.commits_seen
            .store(self.committed.load(Ordering::SeqCst), Ordering::SeqCst);
        self.applied.fetch_add(1, Ordering::SeqCst);
        self.reached.notify_one();
        Ok(())
    }
}

/// The `TxProvider` a user writes to put this provider's offset store under an
/// `ExactlyOnce` projector.
///
/// `nitinol-sqlx` defines none: a transaction over a `PgPool` is that pool's
/// own `begin`, `commit` and `rollback`, and a provider that wrapped them would
/// have to depend on the interpreter crate that declares `TxProvider` — the
/// wrong way round for a provider. So the benchmark carries the one a user
/// would write, which is what makes the number the one a deployment pays.
///
/// Beyond what a user would write, it counts in `committed` the commits that
/// returned `Ok` and says so on `settled`: a commit returning is where the
/// benchmark's window closes, and only the `TxProvider` sees it return.
struct PoolTransactions {
    pool: PgPool,
    committed: Arc<AtomicU64>,
    settled: Arc<Notify>,
}

#[async_trait]
impl TxProvider for PoolTransactions {
    type Tx = PgTransaction<'static>;
    type Error = sqlx::Error;

    async fn begin(&self) -> Result<Self::Tx, Self::Error> {
        self.pool.begin().await
    }

    async fn commit(&self, tx: Self::Tx) -> Result<(), Self::Error> {
        tx.commit().await?;
        self.committed.fetch_add(1, Ordering::SeqCst);
        self.settled.notify_one();
        Ok(())
    }

    async fn rollback(&self, tx: Self::Tx) {
        // The trait gives a rollback nowhere to report to, and there is nothing
        // left worth reporting: a rollback that could not be sent means the
        // connection is going away, and the transaction it held goes with it.
        let _ = tx.rollback().await;
    }
}

fn store_over(pool: &PgPool) -> PostgresStore {
    PostgresStore::new(pool.clone())
        .expect("the event types this benchmark binary linked claim distinct canonical paths")
}

/// A system over `pool` with this backend's whole store behind it, so `Latest`
/// recovery and the snapshot persistor reach the snapshot table.
async fn system_over(ps: &ProcessSystem, pool: &PgPool) -> EventSourceSystem<PostgresStore> {
    EventSourceSystem::builder(ps.clone())
        .with_persistence(PersistenceProvider::new(store_over(pool)))
        .build()
        .await
}

fn fixed_instant() -> Timestamp {
    Timestamp::from_microsecond(SEEDED_AT_MICROSECOND)
        .expect("a microsecond count inside the supported range is a timestamp")
}

/// `count` records numbered from 1, which is what a stream holding nothing
/// accepts.
fn batch(count: u64) -> Vec<AppendingEvent> {
    (1..=count)
        .map(|sequence| AppendingEvent {
            sequence,
            event_type: INCREMENTED,
            payload: Bytes::new(),
            occurred_at: fixed_instant(),
        })
        .collect()
}

/// Written through the journal in one `append` rather than through an
/// activation: what the benchmarks measure is reading a stream back, and an
/// activation writing it would be a second thing in the setup with its own
/// cost.
///
/// Every stream this run seeds has a key of its own — the run's schema is one
/// for all of them, and a second seed under one key would be refused from
/// sequence 1.
async fn seeded(store: &PostgresStore, id: &AggregateId, count: u64) {
    store
        .events()
        .append(id.as_str(), batch(count))
        .await
        .expect("seeding one stream from sequence 1 is an append nothing has taken");
}

/// The same, plus a snapshot taken at `count`.
///
/// The snapshot's sequence is the last record's, so an activation recovering
/// from it replays nothing — which is the thing being measured against a
/// replay of the whole stream.
async fn seeded_with_snapshot(store: &PostgresStore, id: &AggregateId, count: u64) {
    seeded(store, id, count).await;
    store
        .snapshots()
        .save(PersistedSnapshot {
            aggregate_id: id.clone(),
            sequence: count,
            payload: CountCodec::encode(&CountSnapshot(count))
                .expect("a counter's value is eight bytes"),
            created_at: fixed_instant(),
        })
        .await
        .expect("saving the one snapshot of a seeded stream must be taken");
}

/// A projection identifier no iteration in this process has used yet.
fn fresh_projection() -> ProjectionId {
    ProjectionId::new(format!(
        "bench-projection-{}",
        PROJECTIONS.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Wait until `counter` is at least `floor`, looking again each time `changed`
/// is notified, for no longer than `CATCHUP_DEADLINE`.
async fn counted_to(counter: &AtomicU64, changed: &Notify, floor: u64) -> Result<(), Elapsed> {
    let watch = async {
        loop {
            let notified = changed.notified();
            if counter.load(Ordering::SeqCst) >= floor {
                return;
            }
            notified.await;
        }
    };
    tokio::time::timeout(CATCHUP_DEADLINE, watch).await
}

async fn applied_to(applied: &AtomicU64, reached: &Notify, expected: u64) {
    counted_to(applied, reached, expected)
        .await
        .unwrap_or_else(|_| {
            panic!("a projector following a stream of {expected} records must apply all of them")
        });
}

/// Wait for a commit past the `seen` that `project` noted for the last record,
/// which is the commit of the batch holding that record.
async fn committed_past(committed: &AtomicU64, settled: &Notify, seen: u64) {
    counted_to(committed, settled, seen + 1)
        .await
        .unwrap_or_else(|_| {
            panic!(
                "a projector that applied the last record must commit the batch holding it \
                 (commits before that record: {seen})"
            )
        });
}

/// Stop `projector` and wait until it has ended.
///
/// The window has closed by the time this runs: the batch's offset save and
/// commit returned inside it. Waiting for the projector to have ended, rather
/// than for the stop to have been sent, is what keeps this projector's poller
/// off the pool during the next iteration's window.
async fn stopped(projector: &ProjectorHandle) {
    tokio::time::timeout(STOP_DEADLINE, projector.stop())
        .await
        .expect("a projector that was told to stop must end");
}

/// What bringing one aggregate back out of Postgres costs, by replaying its
/// whole stream and by reading a snapshot that covers it.
///
/// Timed: resolving the identity on a system that has no activation for it —
/// which starts one — and the `exec` that reads how far it got. Those two are
/// one window because the activation recovers while the query waits behind it:
/// the query returning the stream's length is what says the recovery finished.
///
/// Not timed: seeding, building each iteration's system, and starting the
/// snapshot persistor the `snapshot` benchmark's aggregate recovers through.
/// A persistor is one process per system and this benchmark builds a system per
/// iteration, so leaving it in the window would measure a process start that a
/// deployment pays once.
///
/// Each iteration builds a system of its own over the run's one pool. That is
/// what makes every iteration a recovery: a system resolves one activation per
/// identity, so asking the same system twice would reach the state already in
/// memory and measure nothing being read back at all.
fn activation(c: &mut Criterion, rt: &Runtime, pool: &PgPool) {
    let ps = rt.block_on(ProcessSystem::new());
    let seeder = store_over(pool);

    let mut group = c.benchmark_group("postgres_activation");
    group.sample_size(10);
    group.warm_up_time(WARM_UP);
    group.measurement_time(ACTIVATION_MEASUREMENT);
    group.sampling_mode(SamplingMode::Flat);

    for count in ACTIVATED {
        let replayed = AggregateId::new(format!("bench-activation-replayed-{count}"));
        let snapshotted = AggregateId::new(format!("bench-activation-snapshotted-{count}"));
        rt.block_on(seeded(&seeder, &replayed, count));
        rt.block_on(seeded_with_snapshot(&seeder, &snapshotted, count));

        group.throughput(Throughput::Elements(count));

        group.bench_with_input(BenchmarkId::new("replay", count), &count, |b, &count| {
            b.to_async(rt).iter_custom(|iters| {
                let ps = ps.clone();
                let pool = pool.clone();
                let id = replayed.clone();
                async move {
                    let mut measured = Duration::ZERO;
                    for _ in 0..iters {
                        let system = system_over(&ps, &pool).await;

                        let started = Instant::now();
                        let aggregate = system.spawn_aggregate::<Counter>(id.clone()).await;
                        let value = aggregate
                            .exec(GetCount)
                            .await
                            .expect("querying a recovered counter must be answered");
                        measured += started.elapsed();

                        assert_eq!(
                            value, count,
                            "a replay of the whole stream must leave the counter at its length"
                        );
                    }
                    measured
                }
            });
        });

        group.bench_with_input(BenchmarkId::new("snapshot", count), &count, |b, &count| {
            b.to_async(rt).iter_custom(|iters| {
                let ps = ps.clone();
                let pool = pool.clone();
                let id = snapshotted.clone();
                async move {
                    let mut measured = Duration::ZERO;
                    for _ in 0..iters {
                        let system = system_over(&ps, &pool).await;
                        system.snapshot_persistor().await;

                        let started = Instant::now();
                        let aggregate = system.spawn_aggregate::<SnapshotCounter>(id.clone()).await;
                        let value = aggregate
                            .exec(GetCount)
                            .await
                            .expect("querying a recovered counter must be answered");
                        measured += started.elapsed();

                        assert_eq!(
                            value, count,
                            "a snapshot taken at the stream's length must leave the counter there \
                             with nothing replayed after it"
                        );
                    }
                    measured
                }
            });
        });
    }

    group.finish();
}

/// What it costs a projection running `ExactlyOnce` to catch up with a stream
/// that was written before it existed.
///
/// Timed: starting the projector, waiting until its read model has counted
/// every record in the stream, and waiting for the commit of the batch holding
/// the last of them to return — the read, `begin`, N runs of `project`, one
/// offset save and one commit.
///
/// Not timed: seeding, the system, the check that the commit left the offset at
/// the stream's length, and stopping the projector afterwards.
///
/// The system is one per stream length: a projector is resolved by its
/// projection identifier, which is new every iteration, so a system asked
/// again starts a projector from nothing all the same.
fn exactly_once(c: &mut Criterion, rt: &Runtime, pool: &PgPool) {
    let ps = rt.block_on(ProcessSystem::new());
    let seeder = store_over(pool);
    let offsets = seeder.projection_offsets();

    let mut group = c.benchmark_group("postgres_projection");
    group.sample_size(10);
    group.warm_up_time(WARM_UP);
    group.sampling_mode(SamplingMode::Flat);

    for (count, measurement) in PROJECTED {
        let followed = AggregateId::new(format!("bench-projection-followed-{count}"));
        rt.block_on(seeded(&seeder, &followed, count));
        let system = rt.block_on(system_over(&ps, pool));
        let system = &system;

        group.measurement_time(measurement);
        group.throughput(Throughput::Elements(count));
        group.bench_with_input(
            BenchmarkId::new("exactly_once", count),
            &count,
            |b, &count| {
                b.to_async(rt).iter_custom(|iters| {
                    let pool = pool.clone();
                    let offsets = offsets.clone();
                    let id = followed.clone();
                    async move {
                        let mut measured = Duration::ZERO;
                        for _ in 0..iters {
                            let applied = Arc::new(AtomicU64::new(0));
                            let reached = Arc::new(Notify::new());
                            let committed = Arc::new(AtomicU64::new(0));
                            let settled = Arc::new(Notify::new());
                            let commits_seen = Arc::new(AtomicU64::new(0));
                            let projector_applied = Arc::clone(&applied);
                            let projector_reached = Arc::clone(&reached);
                            let projector_committed = Arc::clone(&committed);
                            let projector_commits_seen = Arc::clone(&commits_seen);
                            let projection = fresh_projection();
                            let scope = OffsetScope::from(&projection);

                            let started = Instant::now();
                            let projector = system
                                .projector_props(projection, move || CountingProjector {
                                    applied: Arc::clone(&projector_applied),
                                    reached: Arc::clone(&projector_reached),
                                    committed: Arc::clone(&projector_committed),
                                    commits_seen: Arc::clone(&projector_commits_seen),
                                })
                                .with_tx_provider(PoolTransactions {
                                    pool: pool.clone(),
                                    committed: Arc::clone(&committed),
                                    settled: Arc::clone(&settled),
                                })
                                .with_event::<Incremented>()
                                .catchup_from_aggregate(id.clone())
                                .spawn()
                                .await;
                            applied_to(&applied, &reached, count).await;
                            let seen = commits_seen.load(Ordering::SeqCst);
                            committed_past(&committed, &settled, seen).await;
                            measured += started.elapsed();

                            let offset = offsets
                                .load(&scope)
                                .await
                                .expect("a load against a database this run reached must answer");
                            assert_eq!(
                                offset,
                                Some(count),
                                "the commit that settled the catch-up must leave the offset at \
                                 the stream's length"
                            );
                            stopped(&projector).await;
                        }
                        measured
                    }
                });
            },
        );
    }

    group.finish();
}

/// Written out rather than left to `criterion_main!` because the database this
/// run writes in is brought up before any benchmark and taken away after all of
/// them, and because the absence of one ends the run before a benchmark is
/// registered at all.
///
/// What it does otherwise is what `criterion_main!` does: configure from the
/// command line, so `--save-baseline`, `--baseline` and `--profile-time` reach
/// the benchmarks below, and write the summary at the end.
fn main() {
    let Some(url) = postgres::database_url() else {
        return;
    };

    let rt = postgres::runtime();
    let db = rt.block_on(BenchDatabase::bring_up(&url));

    let mut criterion = Criterion::default().configure_from_args();
    activation(&mut criterion, &rt, &db.pool);
    exactly_once(&mut criterion, &rt, &db.pool);
    criterion.final_summary();

    rt.block_on(db.tear_down());
}
