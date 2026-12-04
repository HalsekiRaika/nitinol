//! What a run of the provider's contract tests needs: a Postgres to run
//! against, and stores over it that hold nothing.
//!
//! A database is reached in one of three ways, decided once here rather than
//! in each test:
//!
//! 1. `DATABASE_URL` names one, and that one is used.
//! 2. There is no `DATABASE_URL`, but a container runtime is reachable: a
//!    Postgres is started for this test binary and shared by every test of it
//!    that is running at the same time. The last of them to let go of it
//!    removes the container — on the way out of a test and on the way out of
//!    a panic alike — and a test that asks after that starts another.
//! 3. Neither: nothing is reachable, and the test returns without judging the
//!    provider.
//!
//! Only the third leaves a test passing on no evidence, and it is the only one
//! that may. Once a database has been reached, failing to connect to it, to
//! migrate it, or to keep a clause is a test failure — never a quiet return.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use futures_core::future::BoxFuture;
use linkme::distributed_slice;
use nitinol_persistence::store::Journal;
use nitinol_persistence::{
    EventRegistryEntry, EventType, Family, MediaType, TypeName, EVENT_REGISTRY,
};
use nitinol_sqlx::{PostgresEventStore, PostgresOffsetStore};
use nitinol_store_conformance::offset::OffsetStoreUnderTest;
use nitinol_store_conformance::{Executor, StoreUnderTest};
use sqlx::postgres::PgPoolOptions;
use sqlx::{AssertSqlSafe, Executor as _, PgPool};
use testcontainers::core::WaitFor;
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, Healthcheck, ImageExt};
use testcontainers_modules::postgres::Postgres;

/// The one event type the conformance suite appends.
///
/// The suite keeps its own constant to itself and its reader panics on a load
/// it cannot decode, so a store brought up in a binary that did not collect
/// this type fails every clause that reads anything back.
pub const CONFORMANCE_FACT: EventType =
    EventType::new(Family::new("occ.conformance"), TypeName::new("Fact"));

const OCTETS: MediaType = MediaType::new("application/octet-stream");

/// What a hand-written event type has to place to be collected: the entry
/// `#[derive(Event)]` writes for a domain type, written out here because this
/// crate cannot reach the derive — it is what the umbrella crate depends on.
#[distributed_slice(EVENT_REGISTRY)]
static CONFORMANCE_FACT_ENTRY: EventRegistryEntry = EventRegistryEntry::event(
    concat!(module_path!(), "::CONFORMANCE_FACT"),
    CONFORMANCE_FACT,
    1,
    OCTETS,
);

/// The image a run starts for itself, pinned by digest.
///
/// A tag moves. A database version that changes underneath the suite would
/// change what a green run means with nothing in the repository having changed.
const POSTGRES_IMAGE_TAG: &str =
    "17-alpine@sha256:18cfe3ef5e6815560c98237d6216d1e5119702fb0f3894c8785dd58b8bbe5d73";

/// Postgres accepts connections on TCP only once the real server is up: the
/// temporary one the official image runs while it initialises listens on a unix
/// socket alone, and its log line is otherwise indistinguishable from the real
/// one's.
const READY_PROBE: [&str; 7] = [
    "pg_isready",
    "-h",
    "localhost",
    "-p",
    "5432",
    "-U",
    "postgres",
];

/// Four concurrent writers and a reader is what the conformance suite's
/// concurrency clause runs, and a writer queued behind another's connection
/// makes that clause a sequential run wearing a spawn.
const POOL_CONNECTIONS: u32 = 8;

/// The Postgres a test run reaches, and the stores it brings up over it.
pub struct PostgresBackend {
    /// Held for as long as the test that asked for it. The container is the
    /// one this binary's running tests share, and the last holder to drop it
    /// removes it.
    _container: Option<Arc<ContainerAsync<Postgres>>>,
    url: String,
    admin: PgPool,
}

/// The container this test binary's tests share, held weakly: a test that
/// asks while another still holds it is handed the same one, and once no test
/// holds it the container is gone and the next test starts another.
///
/// The lock is held across starting a container, so two tests asking at once
/// start one between them rather than one each. It is an async lock because
/// each test runs on a runtime of its own and a start is awaited under it.
static SHARED_CONTAINER: OnceLock<tokio::sync::Mutex<Weak<ContainerAsync<Postgres>>>> =
    OnceLock::new();

/// How many schemas this test binary has handed out.
///
/// Process-wide rather than per-backend: `cargo test` runs the test functions
/// of one binary in parallel threads of one process, and every one of them asks
/// for a backend of its own, so a counter each would have them all start again
/// at the same name.
static SCHEMAS: AtomicU64 = AtomicU64::new(0);

/// The Postgres this run has, or `None` when the environment offers none.
///
/// What a store brought up here resolves as it loads is what this test binary
/// linked, so a caller declares its event types by placing entries in the
/// collection slice rather than by handing them over here.
pub async fn postgres_backend() -> Option<PostgresBackend> {
    let (container, url) = match std::env::var("DATABASE_URL") {
        Ok(url) => (None, url),
        Err(_) => match container_runtime_reach() {
            Ok(()) => {
                let container = shared_postgres().await;
                let url = connection_url(&container).await;
                (Some(container), url)
            }
            Err(reason) => {
                eprintln!(
                    "nitinol-sqlx contract tests: nothing to run against, so nothing was judged \
                     (no DATABASE_URL, and {reason})"
                );
                return None;
            }
        },
    };

    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("the database this run reached must accept a connection");

    Some(PostgresBackend {
        _container: container,
        url,
        admin,
    })
}

impl PostgresBackend {
    /// A store holding nothing: a schema of its own, migrated, over a pool of
    /// its own.
    pub async fn bring_up_store(&self) -> Journal {
        let schema = self.migrated_schema().await;
        let store = PostgresEventStore::new(schema.pool())
            .expect("the event types this test binary linked claim distinct canonical paths");
        Journal::from(store)
    }

    /// A migrated schema holding nothing, for a clause that puts more than one
    /// thing over it.
    ///
    /// `bring_up_store` answers with a `Journal` and nothing else, which is
    /// the whole of what a clause about the journal needs. A clause about
    /// offsets needs the journal, the offset table and a read model of
    /// its own to be the *same* database — otherwise the transaction it is
    /// about does not span them — so what it is handed is the schema rather
    /// than one store over it.
    pub async fn migrated_schema(&self) -> MigratedSchema {
        let schema = self.create_schema().await;
        let pool = pool_on(&self.url, &schema, POOL_CONNECTIONS).await;
        PostgresEventStore::migrate(&pool)
            .await
            .expect("the provider's migrations must apply to a database it has reached");
        MigratedSchema {
            url: self.url.clone(),
            schema,
            pool,
        }
    }

    /// A pool onto a schema of its own that nothing has migrated, for a clause
    /// about what migrating it does.
    pub async fn unmigrated_pool(&self) -> PgPool {
        let schema = self.create_schema().await;
        pool_on(&self.url, &schema, POOL_CONNECTIONS).await
    }

    /// A schema no other store in this run writes to.
    ///
    /// `cargo test` runs test functions in parallel and the conformance suite
    /// asks for a store holding nothing seven times over, so a shared table
    /// would have each of them reading another's rows.
    async fn create_schema(&self) -> String {
        let schema = format!(
            "nitinol_sqlx_{}_{}",
            process::id(),
            SCHEMAS.fetch_add(1, Ordering::SeqCst)
        );
        // A schema name cannot be a bind parameter. This one is built here out
        // of a process id and a counter, so the statement carries nothing a
        // caller could have shaped.
        self.admin
            .execute(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
            .await
            .expect("the database this run reached must allow a schema of its own");
        schema
    }
}

/// A migrated schema, and the way back to it for a caller that needs a second
/// set of connections onto the same rows.
pub struct MigratedSchema {
    url: String,
    schema: String,
    pool: PgPool,
}

impl MigratedSchema {
    /// The pool this schema was migrated over.
    ///
    /// A `PgPool` is a handle onto a shared set of connections, so what comes
    /// back holds the same ones rather than opening more.
    pub fn pool(&self) -> PgPool {
        self.pool.clone()
    }

    /// A pool of its own onto the same schema.
    ///
    /// What a clause about two projectors over one database needs: writers
    /// whose transactions are held on connections neither borrowed from the
    /// other, so a writer waiting on a row the other holds is waiting on the
    /// row and not on a connection being handed back.
    pub async fn separate_pool(&self) -> PgPool {
        pool_on(&self.url, &self.schema, POOL_CONNECTIONS).await
    }

    /// A pool of exactly one connection onto the same schema.
    ///
    /// What a clause that reads the database's own activity counters needs. A
    /// backend accumulates what its statements did and publishes it when one of
    /// its own transactions ends, so a statement measured on one connection and
    /// a flush asked for on another measure nothing: the counters still hold
    /// what was published before. One connection makes the statement under
    /// measurement and the flush that publishes it the same backend's.
    pub async fn pinned_pool(&self) -> PgPool {
        pool_on(&self.url, &self.schema, 1).await
    }
}

async fn pool_on(url: &str, schema: &str, connections: u32) -> PgPool {
    let schema = schema.to_owned();
    PgPoolOptions::new()
        .max_connections(connections)
        .after_connect(move |connection, _| {
            let search_path = format!("SET search_path TO {schema}");
            Box::pin(async move {
                connection.execute(AssertSqlSafe(search_path)).await?;
                Ok(())
            })
        })
        .connect(url)
        .await
        .expect("the database this run reached must accept a pool of connections")
}

impl StoreUnderTest for PostgresBackend {
    fn bring_up(&self) -> BoxFuture<'_, Journal> {
        Box::pin(async move { self.bring_up_store().await })
    }
}

impl OffsetStoreUnderTest for PostgresBackend {
    /// The concrete store rather than a `dyn` handle: this provider's
    /// `OffsetStore::Tx` is a `sqlx` transaction, and that association is
    /// what the suite hands back to a caller.
    type Store = PostgresOffsetStore;

    /// A schema of its own, migrated, over a pool of its own: the offset
    /// table is keyed by the rendered scope alone, so two clauses sharing one
    /// schema would have each reading the other's rows.
    fn bring_up(&self) -> BoxFuture<'_, Self::Store> {
        Box::pin(async move {
            let schema = self.migrated_schema().await;
            PostgresOffsetStore::new(schema.pool())
        })
    }
}

/// The caller's runtime, lent to the conformance suite for the clause that
/// needs writers making progress while a reader reads.
pub struct TokioExecutor;

impl Executor for TokioExecutor {
    fn spawn(&self, task: BoxFuture<'static, ()>) -> BoxFuture<'static, ()> {
        let handle = tokio::spawn(task);
        Box::pin(async move {
            handle
                .await
                .expect("a task the suite spawned must run to completion");
        })
    }

    fn yield_now(&self) -> BoxFuture<'static, ()> {
        Box::pin(tokio::task::yield_now())
    }
}

/// The container the running tests of this binary share, started if none of
/// them holds one.
async fn shared_postgres() -> Arc<ContainerAsync<Postgres>> {
    let slot = SHARED_CONTAINER.get_or_init(|| tokio::sync::Mutex::new(Weak::new()));
    let mut held = slot.lock().await;
    if let Some(container) = held.upgrade() {
        return container;
    }
    let container = Arc::new(start_postgres().await);
    *held = Arc::downgrade(&container);
    container
}

async fn start_postgres() -> ContainerAsync<Postgres> {
    Postgres::default()
        .with_tag(POSTGRES_IMAGE_TAG)
        .with_health_check(
            Healthcheck::cmd(READY_PROBE)
                .with_interval(Duration::from_millis(250))
                .with_timeout(Duration::from_secs(5))
                .with_retries(240),
        )
        .with_ready_conditions(vec![WaitFor::healthcheck()])
        .start()
        .await
        .expect("a container runtime this run reached must start the pinned Postgres image")
}

async fn connection_url(container: &ContainerAsync<Postgres>) -> String {
    let host = container
        .get_host()
        .await
        .expect("a started container must report the host it is reachable at");
    let port = container
        .get_host_port_ipv4(5432)
        .await
        .expect("a started Postgres container must report its mapped port");
    format!("postgres://postgres:postgres@{host}:{port}/postgres")
}

/// Whether a container runtime is reachable, and what stood in the way when it
/// is not.
///
/// Reaching one is what separates a run that starts its own database from a run
/// that has nothing to judge, so the answer is a connection that either
/// succeeds or does not, rather than a socket file that happens to exist.
fn container_runtime_reach() -> Result<(), String> {
    let socket = match std::env::var("DOCKER_HOST") {
        // A host configured as tcp:// or ssh:// is taken at its word. Nothing
        // here can tell "not configured" from "configured and down", and
        // reading the second as the first would turn a broken environment into
        // a run that judged nothing and said it was fine.
        Ok(host) => match host.strip_prefix("unix://") {
            Some(path) => PathBuf::from(path),
            None => return Ok(()),
        },
        Err(_) => default_socket().ok_or_else(|| {
            "no container runtime socket exists at any of the usual locations".to_owned()
        })?,
    };

    connects(&socket)
}

/// Where a container runtime's socket is looked for, in the order the runner
/// itself looks.
fn default_socket() -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("/var/run/docker.sock")];
    if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
        candidates.push(Path::new(&runtime_dir).join(".docker/run/docker.sock"));
    }
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(Path::new(&home).join(".docker/run/docker.sock"));
        candidates.push(Path::new(&home).join(".docker/desktop/docker.sock"));
    }
    candidates.into_iter().find(|candidate| candidate.exists())
}

fn connects(socket: &Path) -> Result<(), String> {
    UnixStream::connect(socket).map(|_| ()).map_err(|failure| {
        format!(
            "the container runtime socket at {} refused a connection: {failure}",
            socket.display()
        )
    })
}
