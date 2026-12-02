use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use crate::error::{SendError, ShutdownTimeout};
use crate::ident::{Pid, ProcessName};
use crate::process::spawn::SpawnEnv;
use crate::process::spawnable::SpawnDispatch;
use crate::process::{
    AnyProxy, BoxedMessage, DeadLetterProcess, DeadLetterProxy, Flush, MailboxCapacity,
    PipeCapacity, Process, ProcessProxy, ProcessRegistry, Props, Receive, Resident, ResidentTable,
    StashCapacity, Stream, SupervisionStrategy,
};

/// The well-known topic name for the dead-letter stream.
const DEAD_LETTERS_TOPIC: &str = "$dead-letters";

/// The well-known process name for the dead-letter process.
const DEAD_LETTER_PROCESS_NAME: &str = "$dead-letter";

/// A handle to the system dead-letter stream.
///
/// Obtained from [`ProcessSystem::dead_letter_stream`].
pub struct DeadLetterStream(ProcessProxy<Stream<BoxedMessage>>);

impl DeadLetterStream {
    /// Returns the pid of the dead-letter stream.
    pub fn pid(&self) -> Pid {
        self.0.pid()
    }

    /// Subscribes `proxy` to every dead letter. Each
    /// [`DeadLetter`](crate::DeadLetter) arrives wrapped in a [`BoxedMessage`].
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] if the dead-letter stream has stopped. The stream
    /// is persistent, so this does not happen in practice.
    pub async fn subscribe<P>(&self, proxy: ProcessProxy<P>) -> Result<(), SendError>
    where
        P: Process + Receive<BoxedMessage, Response = ()>,
    {
        self.0.subscribe(proxy).await
    }

    /// Removes the subscriber identified by `pid`.
    ///
    /// # Errors
    ///
    /// Returns [`SendError`] if the dead-letter stream has stopped. The stream
    /// is persistent, so this does not happen in practice.
    pub async fn unsubscribe(&self, pid: Pid) -> Result<(), SendError> {
        self.0.unsubscribe(pid).await
    }
}

/// Configuration for a [`ProcessSystem`], and the only place it can be set.
///
/// Obtained from [`ProcessSystem::builder`]. Each `with_default_*` axis names
/// the value a `Props` field left at `Inherit` decays to at spawn time;
/// [`build`][Self::build] then performs the construction and hands back a system
/// carrying them.
pub struct ProcessSystemBuilder {
    default_idle_timeout: Option<Duration>,
    default_mailbox_capacity: MailboxCapacity,
    default_stash_capacity: StashCapacity,
    default_pipe_capacity: PipeCapacity,
}

impl ProcessSystemBuilder {
    /// Set a system-wide default idle timeout applied to all user processes whose
    /// `IdleTimeout` is `Inherit`. Consumes `self` and returns `Self` for chaining.
    pub fn with_default_idle_timeout(mut self, timeout: Duration) -> Self {
        self.default_idle_timeout = Some(timeout);
        self
    }

    /// Set the system-wide default mailbox capacity.
    pub fn with_default_mailbox_capacity(mut self, capacity: MailboxCapacity) -> Self {
        self.default_mailbox_capacity = capacity;
        self
    }

    /// Set the system-wide default stash capacity.
    pub fn with_default_stash_capacity(mut self, capacity: StashCapacity) -> Self {
        self.default_stash_capacity = capacity;
        self
    }

    /// Set the system-wide default pipe capacity.
    pub fn with_default_pipe_capacity(mut self, capacity: PipeCapacity) -> Self {
        self.default_pipe_capacity = capacity;
        self
    }

    /// Build the system: start the dead-letter infrastructure and settle the
    /// configured defaults into the handle that is returned.
    ///
    /// This is construction, not just configuration — the dead-letter stream and
    /// process are running by the time it returns, so the first spawn already has
    /// somewhere to route to.
    ///
    /// # Panics
    ///
    /// Panics if called outside a Tokio runtime.
    pub async fn build(self) -> ProcessSystem {
        let registry = ProcessRegistry::new();

        // Bootstrap env for the dead-letter stream + process. The configured
        // defaults are deliberately withheld from it: the dead-letter
        // infrastructure is persistent, and a system that reaped its own
        // dead-letter stream on the caller's idle timeout would silently lose
        // every dead letter from then on.
        let bootstrap_env = SpawnEnv::detached(registry.clone(), None);

        // Spawn the dead-letter stream (persistent — must not be affected by any idle timeout).
        let dl_stream_props: Props<Stream<BoxedMessage>> = Props::new(Stream::new)
            .with_supervision_strategy(SupervisionStrategy::Resume)
            .with_name(ProcessName::new(DEAD_LETTERS_TOPIC));
        let dl_stream: ProcessProxy<Stream<BoxedMessage>> =
            bootstrap_env.spawn(dl_stream_props).await;

        // Spawn the dead-letter process (persistent — captures the stream proxy and registry).
        let dl_stream_for_producer = dl_stream.clone();
        let registry_for_producer = registry.clone();
        let dl_process_props = Props::new(move || {
            DeadLetterProcess::new(
                dl_stream_for_producer.clone(),
                registry_for_producer.clone(),
            )
        })
        .with_supervision_strategy(SupervisionStrategy::Resume)
        .with_name(ProcessName::new(DEAD_LETTER_PROCESS_NAME));
        let dl_process = bootstrap_env.spawn(dl_process_props).await;

        ProcessSystem {
            inner: Arc::new(SystemInner {
                registry,
                dead_letter_process: dl_process,
                dead_letter_stream: DeadLetterStream(dl_stream),
                residents: ResidentTable::new(),
                default_idle_timeout: self.default_idle_timeout,
                default_mailbox_capacity: self.default_mailbox_capacity,
                default_stash_capacity: self.default_stash_capacity,
                default_pipe_capacity: self.default_pipe_capacity,
            }),
        }
    }
}

/// One process system, addressed through a cheaply cloned handle.
///
/// Cloning a `ProcessSystem` names the same instance rather than creating a
/// second one: every clone observes the same process registry, the same
/// dead-letter stream, and the same defaults. Keeping the instance single is
/// this type's job, so callers share it by cloning rather than by wrapping it in
/// an `Arc`, and the entry points below stay by-reference — whether to clone is
/// the caller's decision, not one this API makes for them.
///
/// Configuration is fixed before any handle exists. The `with_default_*` axes
/// live on [`ProcessSystemBuilder`], and
/// [`build`][ProcessSystemBuilder::build] settles them; a built system has no
/// way to be reconfigured, so no clone can observe defaults that differ from
/// another's.
///
/// Dropping a `ProcessSystem`, even its last clone, stops no process; stop them
/// all with [`Shutdown`].
#[derive(Clone)]
pub struct ProcessSystem {
    inner: Arc<SystemInner>,
}

/// The instance every [`ProcessSystem`] handle shares.
struct SystemInner {
    registry: ProcessRegistry,
    dead_letter_process: ProcessProxy<DeadLetterProcess>,
    dead_letter_stream: DeadLetterStream,
    residents: ResidentTable,
    default_idle_timeout: Option<Duration>,
    default_mailbox_capacity: MailboxCapacity,
    default_stash_capacity: StashCapacity,
    default_pipe_capacity: PipeCapacity,
}

impl ProcessSystem {
    /// Build a system with the default configuration.
    ///
    /// Shorthand for `ProcessSystem::builder().build().await`; reach for
    /// [`builder`][Self::builder] when any of the system-wide defaults has to be
    /// set.
    ///
    /// # Panics
    ///
    /// Panics if called outside a Tokio runtime.
    pub async fn new() -> Self {
        Self::builder().build().await
    }

    /// Begin configuring a system.
    ///
    /// The `with_default_*` axes exist on the builder alone. Reconfiguring a
    /// system after it has been built — and after clones of it may already be in
    /// flight — is a **compile error** rather than a change some handles would
    /// see and others would not:
    ///
    /// ```compile_fail
    /// # use std::time::Duration;
    /// # use nitinol_runtime::ProcessSystem;
    /// # async fn bad() {
    /// let system = ProcessSystem::new().await;
    /// // compile error: `with_default_idle_timeout` lives on `ProcessSystemBuilder`
    /// let _ = system.with_default_idle_timeout(Duration::from_secs(30));
    /// # }
    /// ```
    ///
    /// The same default, set where it belongs, compiles:
    ///
    /// ```rust,no_run
    /// # use std::time::Duration;
    /// # use nitinol_runtime::ProcessSystem;
    /// # async fn wiring() {
    /// let system = ProcessSystem::builder()
    ///     .with_default_idle_timeout(Duration::from_secs(30))
    ///     .build()
    ///     .await;
    /// # let _ = system;
    /// # }
    /// ```
    pub fn builder() -> ProcessSystemBuilder {
        ProcessSystemBuilder {
            default_idle_timeout: None,
            default_mailbox_capacity: MailboxCapacity::Inherit,
            default_stash_capacity: StashCapacity::Inherit,
            default_pipe_capacity: PipeCapacity::Inherit,
        }
    }

    /// Returns a reference to the dead-letter stream handle.
    pub fn dead_letter_stream(&self) -> &DeadLetterStream {
        &self.inner.dead_letter_stream
    }

    /// Starts a new process from `spawnable`.
    ///
    /// A [`Props<P>`](Props) returns a [`ProcessProxy<P>`](ProcessProxy). A
    /// [`StreamProps<T>`](crate::StreamProps) starts the stream for its topic
    /// and returns `Result<ProcessProxy<Stream<T>>, SpawnError>`.
    ///
    /// # Errors
    ///
    /// For a [`StreamProps`](crate::StreamProps), returns
    /// [`SpawnError`](crate::error::SpawnError) if a stream already exists for
    /// its topic.
    ///
    /// # Shutdown
    ///
    /// Once a [`shutdown`](Shutdown::shutdown) has begun, the process is not
    /// started: the proxy returned names a process that never ran, whose
    /// [`state`](ProcessProxy::state) is
    /// [`Stopped`](crate::ProcessState::Stopped). A `StreamProps` is still
    /// `Ok` with such a proxy.
    ///
    /// # Panics
    ///
    /// Panics if called outside a Tokio runtime.
    #[allow(private_bounds)]
    pub async fn spawn<S: SpawnDispatch>(&self, spawnable: S) -> S::Output {
        let env = self.spawn_env();
        spawnable.spawn_with(&env).await
    }

    /// Returns the resident process of type `P`, starting it from
    /// [`Resident::props`] on the first call.
    ///
    /// Later calls through this system or any clone of it return a proxy to the
    /// same process, and concurrent first calls start only one. The process is
    /// never reaped by an idle timeout (see [`Resident`]).
    ///
    /// # Shutdown
    ///
    /// Once a [`shutdown`](Shutdown::shutdown) has begun, a type not started
    /// before is not started now: the proxy returned names a process that never
    /// ran, whose [`state`](ProcessProxy::state) is
    /// [`Stopped`](crate::ProcessState::Stopped), and later calls return it
    /// too. A type started before returns its process, stopped by the
    /// shutdown.
    ///
    /// # Panics
    ///
    /// Panics if called outside a Tokio runtime, or if the task that starts the
    /// resident dies before handing back its proxy, for example because
    /// `P::props()` panics.
    pub async fn spawn_resident<P: Resident>(&self) -> ProcessProxy<P> {
        let env = self.spawn_env();
        self.inner.residents.resolve::<P>(&env).await
    }

    /// The resolved parameters shared by every top-level spawn through this
    /// system, whether the caller asked for a plain spawn or for a resident.
    fn spawn_env(&self) -> SpawnEnv {
        SpawnEnv::top_level(
            self.inner.registry.clone(),
            DeadLetterProxy::new(self.inner.dead_letter_process.user_tx.clone()),
            self.inner.default_idle_timeout,
            self.inner.default_mailbox_capacity,
            self.inner.default_stash_capacity,
            self.inner.default_pipe_capacity,
        )
    }

    /// Returns the running process with `pid`, or `None` if there is none.
    pub async fn lookup(&self, pid: Pid) -> Option<AnyProxy> {
        self.inner.registry.lookup(pid).await
    }

    /// Returns the running process registered under `name`, or `None` if there
    /// is none.
    pub async fn lookup_by_name(&self, name: &ProcessName) -> Option<AnyProxy> {
        self.inner.registry.lookup_by_name(name).await
    }

    /// Returns where the system is in its lifecycle now.
    ///
    /// Every clone of this system reads the same state.
    pub fn state(&self) -> SystemState {
        let registry = &self.inner.registry;
        // Two reads, yet consistent: a closed registry never reopens, and once
        // closed it only loses processes, so an empty one stays empty.
        if !registry.is_closed() {
            SystemState::Running
        } else if registry.pids().is_empty() {
            SystemState::Stopped
        } else {
            SystemState::ShuttingDown
        }
    }

    /// Every registered process but the dead-letter stream and process.
    fn user_pids(&self) -> Vec<Pid> {
        let infrastructure = [
            self.inner.dead_letter_process.pid(),
            self.inner.dead_letter_stream.pid(),
        ];
        self.inner
            .registry
            .pids()
            .into_iter()
            .filter(|pid| !infrastructure.contains(pid))
            .collect()
    }

    /// Returns once `done` holds, re-checking it after each process leaves the
    /// registry.
    async fn wait_until(&self, mut done: impl FnMut() -> bool) {
        // Subscribed before `done` is first read, so a process leaving between
        // that read and the wait still wakes it.
        let mut unregistered = self.inner.registry.subscribe_unregistered();
        while !done() {
            unregistered
                .changed()
                .await
                .expect("the registry this system holds keeps the sender alive");
        }
    }

    /// Stops `proxy`'s process and returns once it has left the registry.
    async fn stop_and_wait<P: Process>(&self, proxy: &ProcessProxy<P>) {
        // A process already stopped by a concurrent shutdown refuses the Stop,
        // and has left or is leaving the registry all the same.
        let _ = proxy.stop().await;
        let pid = proxy.pid();
        self.wait_until(|| !self.inner.registry.pids().contains(&pid))
            .await;
    }
}

/// Where a [`ProcessSystem`] is in its lifecycle.
///
/// Read with [`ProcessSystem::state`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemState {
    /// No [`shutdown`](Shutdown::shutdown) has begun, and spawns start
    /// processes.
    Running,
    /// A shutdown has begun, and some process, perhaps one of the dead-letter
    /// processes, has not stopped yet. Spawns are refused.
    ShuttingDown,
    /// Every process has stopped, the dead-letter processes included. Spawns
    /// are refused.
    Stopped,
}

/// A system that can stop every process it hosts.
///
/// [`shutdown`](Self::shutdown) sends a stop to every process without a
/// parent, refuses every later spawn, and returns once every process has
/// stopped.
///
/// # The order of a shutdown
///
/// 1. Spawns are refused from here on, through every handle and from inside
///    any process.
/// 2. Every process without a parent is sent a stop, as by
///    [`ProcessProxy::stop`]: it finishes the message it is handling, runs
///    [`on_stop`](Process::on_stop), and stops its children.
///    A child is not sent one; its parent stops it. Nor is the process that
///    waits for the reply of an
///    [`ask_with_timeout`](ProcessProxy::ask_with_timeout): it leaves once the
///    reply arrives or its destination stops, so the asker gets the reply
///    rather than a timeout.
/// 3. Once every one of those processes has left, the dead-letter process
///    handles every dead letter already sent to it, including those sent from
///    `on_stop`, and stops.
/// 4. The dead-letter stream stops last.
///
/// # A refused spawn
///
/// A spawn made after the shutdown began returns a proxy, as ever, to a process
/// that never started: its [`state`](ProcessProxy::state) is
/// [`Stopped`](crate::ProcessState::Stopped) from the start, its
/// [`on_start`](Process::on_start) does not run, and
/// [`tell`](ProcessProxy::tell), [`ask`](ProcessProxy::ask) and
/// [`stop`](ProcessProxy::stop) fail as they do for a stopped process.
///
/// # When the time runs out
///
/// [`shutdown_with_timeout`](Self::shutdown_with_timeout) forces nothing. The
/// processes still registered keep running towards their end, spawns stay
/// refused, the system reads [`SystemState::ShuttingDown`], and a later
/// `shutdown` waits for the rest. A process that must not be waited for can be
/// found with [`ProcessSystem::lookup`] and poisoned.
///
/// # What this is not
///
/// - **Not [`Drop`].** Dropping a system stops nothing: stopping takes an
///   `.await`, and other clones may still be in use. A shutdown is the explicit
///   step that stops processes, in the order above.
/// - **Not [`ProcessProxy::stop`].** `stop` asks one process to stop, and that
///   process stops its own children. A shutdown asks the system: it stops every
///   process without a parent, refuses later spawns, and waits for every
///   process to leave.
/// - **Like a graceful server shutdown, with two differences.** As with axum or
///   Tokio, new work is refused at once and the work in progress is waited for.
///   Here a refusal appears as the proxy of a process that never started rather
///   than as an error, and a timeout hands back what is still running rather
///   than ending it.
pub trait Shutdown {
    /// Sends a stop to every process without a parent, refuses every later
    /// spawn, and returns once every process has stopped.
    ///
    /// Calling it again, from any clone, at the same time or later, returns
    /// once the same is true.
    fn shutdown(&self) -> impl Future<Output = ()> + Send;

    /// [`shutdown`](Self::shutdown), waited for at most `timeout`.
    ///
    /// # Errors
    ///
    /// Returns [`ShutdownTimeout`] naming the processes still registered if
    /// they have not all stopped within `timeout`. Nothing is forced; see
    /// [the trait docs](Self#when-the-time-runs-out).
    fn shutdown_with_timeout(
        &self,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), ShutdownTimeout>> + Send;
}

impl Shutdown for ProcessSystem {
    async fn shutdown(&self) {
        let registry = &self.inner.registry;
        registry.close();

        // `close` and `register` take the same lock, so no top-level process
        // joins after this read: one pass reaches each of them.
        for pid in registry.top_level_pids() {
            if let Some(proxy) = registry.lookup(pid).await {
                // A process that has already stopped refuses the Stop, and
                // needs none.
                let _ = proxy.stop().await;
            }
        }
        self.wait_until(|| self.user_pids().is_empty()).await;

        // A lifecycle loop takes a Stop ahead of its mailbox and drops what is
        // still queued, which here is the dead letters the user processes sent
        // from `on_stop`. `Flush` is answered only after every envelope queued
        // ahead of it, so they are handled before the Stop is sent. It fails
        // only if a concurrent shutdown already stopped the process.
        let dead_letter_process = &self.inner.dead_letter_process;
        let _ = dead_letter_process.ask(Flush).await;
        self.stop_and_wait(dead_letter_process).await;
        self.stop_and_wait(&self.inner.dead_letter_stream.0).await;
    }

    async fn shutdown_with_timeout(&self, timeout: Duration) -> Result<(), ShutdownTimeout> {
        tokio::time::timeout(timeout, self.shutdown())
            .await
            .map_err(|_| ShutdownTimeout {
                remaining: self.user_pids(),
            })
    }
}
