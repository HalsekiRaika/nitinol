//! Integration tests for `ctx.fail(Failure)` as the process-failure channel.
//!
//! These tests pin down:
//! - a handler's `Receive::Error` reaches the asker only; it does not drive
//!   the supervision strategy (neither Restart nor Stop)
//! - a `Failure` declared with `ctx.fail` from a handler, a hook or a user
//!   driver's `apply` drives the strategy, and a process it ends reaches its
//!   watchers as `TerminatedReason::Failed { at, expected, exhausted }`
//! - `expected` is `true` for `Failure::Unavailable` and `false` for
//!   `Failure::Corrupt`; the last declaration in one handler is the one taken
//! - Resume does not accept `Corrupt`: the process ends as under Stop
//! - Restart counts the failure first and, if the restarts are used up, ends
//!   at once with `exhausted: true` without waiting `retry_after`; otherwise it
//!   runs `on_stop`, waits `retry_after` (the state is the one the failure
//!   happened in: `Running`, or `Starting` after a first `on_start`), and only
//!   then calls the producer and `on_start`
//! - a `stop()` during the `retry_after` wait ends the process as `Stopped`
//!   without calling the producer
//! - a `fail` in `on_start` ends the process at `Start` before it handles any
//!   message; a `fail` in the `on_start` after a restart is counted again
//! - a `fail` in `on_stop` does not drive the strategy; it turns a `Stopped` or
//!   `Timeout` end into `Failed { at: Stop, .. }`, and leaves an end that is
//!   already `Failed` as it was
//! - an `ask` whose handler answers `Ok` and declares a failure still gets the
//!   answer
//!
//! Tests marked `start_paused` run on tokio's paused clock, the same clock the
//! restart window and `retry_after` are measured on, so the waits are exact
//! and take no wall-clock time.

use super::common;

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, Notify};
use tokio::time::Instant;

use nitinol_runtime::error::AskError;
use nitinol_runtime::ident::Pid;
use nitinol_runtime::process::{Driver, Process, ProcessContext, ProcessProxy, Receive};
use nitinol_runtime::{
    FailedAt, Failure, IdleTimeout, ProcessState, ProcessSystem, Props, SupervisionStrategy,
    Terminated, TerminatedReason,
};

use common::{watcher_props, Barrier, TestError, WatchPid};

/// How long a wait on the real clock may take before the test fails.
const LIMIT: Duration = Duration::from_secs(5);

/// How long a wait on the paused clock may take before the test fails. Longer
/// than every `retry_after` used here, so a restart that does wait still ends
/// the wait.
const VIRTUAL_LIMIT: Duration = Duration::from_secs(120);

/// The `retry_after` of the tests that measure the wait.
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// How far before `RETRY_AFTER` the test looks for a rebuild that came early.
const EARLY: Duration = Duration::from_millis(100);

/// A restart window long enough that no failure in a test falls out of it.
const WINDOW: Duration = Duration::from_secs(60);

/// What `AnswerAndDeclare` answers.
const ANSWER: u32 = 42;

const FIXTURE_LOCK: &str = "a fixture lock guards only a read or a push, so no holder panics";

async fn wait_until(what: &str, limit: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn restart(max_retries: u32) -> SupervisionStrategy {
    SupervisionStrategy::restart(max_retries, WINDOW).expect("a non-zero window is valid")
}

fn failed(at: FailedAt, expected: bool, exhausted: bool) -> TerminatedReason {
    TerminatedReason::Failed {
        at,
        expected,
        exhausted,
    }
}

// The failure a fixture declares

/// A `Failure` to declare, kept as a `Copy` value so a test can hand the same
/// kind to a message, a hook or a driver.
#[derive(Debug, Clone, Copy)]
enum FailKind {
    Unavailable(Option<Duration>),
    Corrupt,
}

impl FailKind {
    fn failure(self, origin: &str) -> Failure {
        match self {
            Self::Unavailable(retry_after) => Failure::Unavailable {
                source: format!("the fixture's dependency is gone ({origin})").into(),
                retry_after,
            },
            Self::Corrupt => Failure::Corrupt {
                source: format!("the fixture's state is broken ({origin})").into(),
            },
        }
    }
}

// A point a hook stops at until the test lets it through

#[derive(Clone, Default)]
struct Gate {
    entered: Arc<AtomicBool>,
    release: Arc<Notify>,
}

impl Gate {
    async fn pass(&self) {
        self.entered.store(true, Ordering::SeqCst);
        self.release.notified().await;
    }

    async fn wait_entered(&self) {
        let entered = self.entered.clone();
        wait_until("the hook to reach its gate", LIMIT, move || {
            entered.load(Ordering::SeqCst)
        })
        .await;
    }

    fn open(&self) {
        self.release.notify_one();
    }
}

// The supervised process

/// What a `Subject` counts, and what its hooks are told to do. One `Probe` is
/// shared by every state the producer builds, so the counts span restarts.
#[derive(Default)]
struct Probe {
    produced: AtomicU32,
    starts: AtomicU32,
    stops: AtomicU32,
    pings: AtomicU32,
    /// The first `on_start` stops here until the test opens it.
    start_gate: Mutex<Option<Gate>>,
    /// What each `on_start` declares, in the order the starts happen. A start
    /// past the end of the list declares nothing.
    start_failures: Mutex<VecDeque<Option<FailKind>>>,
    /// What every `on_stop` declares.
    stop_failure: Option<FailKind>,
}

impl Probe {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn failing_on_stop(kind: FailKind) -> Arc<Self> {
        Arc::new(Self {
            stop_failure: Some(kind),
            ..Self::default()
        })
    }

    fn failing_on_start(gate: Option<Gate>, failures: Vec<Option<FailKind>>) -> Arc<Self> {
        Arc::new(Self {
            start_gate: Mutex::new(gate),
            start_failures: Mutex::new(failures.into()),
            ..Self::default()
        })
    }

    fn produced(&self) -> u32 {
        self.produced.load(Ordering::SeqCst)
    }

    fn starts(&self) -> u32 {
        self.starts.load(Ordering::SeqCst)
    }

    fn stops(&self) -> u32 {
        self.stops.load(Ordering::SeqCst)
    }

    fn pings(&self) -> u32 {
        self.pings.load(Ordering::SeqCst)
    }
}

struct Subject {
    probe: Arc<Probe>,
}

impl Process for Subject {
    async fn on_start(&mut self, ctx: &mut ProcessContext<Self>) {
        self.probe.starts.fetch_add(1, Ordering::SeqCst);
        let gate = self.probe.start_gate.lock().expect(FIXTURE_LOCK).take();
        if let Some(gate) = gate {
            gate.pass().await;
        }
        let declared = self
            .probe
            .start_failures
            .lock()
            .expect(FIXTURE_LOCK)
            .pop_front()
            .flatten();
        if let Some(kind) = declared {
            ctx.fail(kind.failure("on_start"));
        }
    }

    async fn on_stop(&mut self, ctx: &mut ProcessContext<Self>) {
        self.probe.stops.fetch_add(1, Ordering::SeqCst);
        if let Some(kind) = self.probe.stop_failure {
            ctx.fail(kind.failure("on_stop"));
        }
    }
}

/// Declares the failure and answers `Ok`.
struct Declare(FailKind);

/// Declares the first failure, then the second, in one handler.
struct DeclareTwice(FailKind, FailKind);

/// Answers `Err` and declares nothing.
struct Reject;

/// Answers `Ok(ANSWER)` and declares `Unavailable`.
struct AnswerAndDeclare;

/// Answers `Ok` and counts itself.
struct Ping;

impl Receive<Declare> for Subject {
    type Response = ();
    type Error = Infallible;
    async fn recv(
        &mut self,
        msg: Declare,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<(), Infallible> {
        ctx.fail(msg.0.failure("handler"));
        Ok(())
    }
}

impl Receive<DeclareTwice> for Subject {
    type Response = ();
    type Error = Infallible;
    async fn recv(
        &mut self,
        msg: DeclareTwice,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<(), Infallible> {
        ctx.fail(msg.0.failure("first declaration"));
        ctx.fail(msg.1.failure("last declaration"));
        Ok(())
    }
}

impl Receive<Reject> for Subject {
    type Response = ();
    type Error = TestError;
    async fn recv(&mut self, _: Reject, _ctx: &mut ProcessContext<Self>) -> Result<(), TestError> {
        Err(TestError("the request is rejected".to_string()))
    }
}

impl Receive<AnswerAndDeclare> for Subject {
    type Response = u32;
    type Error = Infallible;
    async fn recv(
        &mut self,
        _: AnswerAndDeclare,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<u32, Infallible> {
        ctx.fail(FailKind::Unavailable(None).failure("answering handler"));
        Ok(ANSWER)
    }
}

impl Receive<Ping> for Subject {
    type Response = ();
    type Error = Infallible;
    async fn recv(&mut self, _: Ping, _ctx: &mut ProcessContext<Self>) -> Result<(), Infallible> {
        self.probe.pings.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// Props whose producer counts each state it builds.
fn subject_props(probe: Arc<Probe>, strategy: SupervisionStrategy) -> Props<Subject> {
    Props::new(move || {
        probe.produced.fetch_add(1, Ordering::SeqCst);
        Subject {
            probe: probe.clone(),
        }
    })
    .with_supervision_strategy(strategy)
    .with_idle_timeout(IdleTimeout::Persistent)
}

/// A user driver whose `apply` declares the failure it is sent.
struct DeclaringDriver {
    rx: mpsc::Receiver<FailKind>,
}

impl Driver<Subject> for DeclaringDriver {
    type Event = FailKind;

    async fn next(&mut self) -> Option<FailKind> {
        self.rx.recv().await
    }

    async fn apply(
        &mut self,
        _state: &mut Subject,
        ctx: &mut ProcessContext<Subject>,
        ev: FailKind,
    ) {
        ctx.fail(ev.failure("driver"));
    }
}

// Watching

type Received = Arc<tokio::sync::Mutex<Option<Terminated>>>;

/// Spawns a watcher of `target` and returns once the watch has been sent.
async fn watch(system: &ProcessSystem, target: Pid) -> Received {
    let received: Received = Arc::new(tokio::sync::Mutex::new(None));
    let watcher = system
        .spawn(watcher_props(received.clone(), IdleTimeout::Persistent))
        .await;
    watcher
        .tell(WatchPid { pid: target })
        .await
        .expect("a running watcher accepts a tell");
    watcher
        .ask(Barrier)
        .await
        .expect("the barrier returns once the watch has been sent");
    received
}

/// Waits for the `Terminated` the watcher gets, and returns its reason.
async fn terminated_reason(received: &Received, target: Pid, limit: Duration) -> TerminatedReason {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(terminated) = *received.lock().await {
            assert_eq!(
                terminated.who, target,
                "the watcher watches only the target"
            );
            return terminated.why;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the Terminated of {target}"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

async fn spawn_started(
    system: &ProcessSystem,
    probe: &Arc<Probe>,
    strategy: SupervisionStrategy,
) -> ProcessProxy<Subject> {
    let proxy = system.spawn(subject_props(probe.clone(), strategy)).await;
    let started = probe.clone();
    wait_until("the first on_start", LIMIT, move || started.starts() >= 1).await;
    proxy
}

// (a) `Receive::Error` is a reply only

/// Given a process under Restart,
/// when a handler answers `Err` and declares nothing,
/// then the asker gets the error, the producer is not called again and the
/// process goes on handling messages.
#[tokio::test]
async fn a_handler_error_reaches_the_asker_and_does_not_restart() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, restart(5)).await;

    let answer = proxy.ask(Reject).await;

    assert!(
        matches!(answer, Err(AskError::Handler(TestError(ref text))) if text == "the request is rejected"),
        "the asker gets the handler's own error, got {answer:?}"
    );
    proxy
        .ask(Ping)
        .await
        .expect("the process goes on after an Err reply");
    assert_eq!(
        probe.produced(),
        1,
        "an Err reply must not rebuild the state"
    );
    assert_eq!(probe.starts(), 1, "an Err reply must not rerun on_start");
    assert_eq!(probe.stops(), 0, "an Err reply must not run on_stop");
}

/// Given a process under Stop,
/// when a handler answers `Err` and declares nothing,
/// then the process is not stopped and handles the next message.
#[tokio::test]
async fn a_handler_error_does_not_stop_a_process_under_stop() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, SupervisionStrategy::Stop).await;

    let answer = proxy.ask(Reject).await;

    assert!(
        matches!(answer, Err(AskError::Handler(_))),
        "the asker gets the handler's error, got {answer:?}"
    );
    proxy
        .ask(Ping)
        .await
        .expect("an Err reply must not stop the process");
    assert_eq!(probe.stops(), 0, "an Err reply must not run on_stop");
    assert_eq!(proxy.state(), ProcessState::Running);
}

// (b) Unavailable under Stop

/// Given a watched process under Stop,
/// when a handler declares `Unavailable`,
/// then the watcher is told `Failed { at: Running, expected: true,
/// exhausted: false }`.
#[tokio::test]
async fn unavailable_under_stop_ends_failed_running_expected() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, SupervisionStrategy::Stop).await;
    let received = watch(&system, proxy.pid()).await;

    proxy
        .tell(Declare(FailKind::Unavailable(None)))
        .await
        .expect("a running process accepts a tell");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Running, true, false)
    );
    assert_eq!(probe.produced(), 1, "Stop does not rebuild the state");
}

// (c) A failure in `on_start`

/// Given a watched process under Stop whose `on_start` is held at a gate, with
/// a message already in its mailbox,
/// when that `on_start` declares `Unavailable`,
/// then the watcher is told `Failed { at: Start, expected: true,
/// exhausted: false }`, and the queued message is never handled.
#[tokio::test]
async fn a_failure_in_on_start_ends_failed_start_before_any_message() {
    let system = ProcessSystem::new().await;
    let gate = Gate::default();
    let probe =
        Probe::failing_on_start(Some(gate.clone()), vec![Some(FailKind::Unavailable(None))]);
    let proxy = system
        .spawn(subject_props(probe.clone(), SupervisionStrategy::Stop))
        .await;
    gate.wait_entered().await;
    let received = watch(&system, proxy.pid()).await;
    proxy
        .tell(Ping)
        .await
        .expect("a starting process accepts a tell into its mailbox");

    gate.open();

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Start, true, false)
    );
    assert_eq!(
        probe.pings(),
        0,
        "a process whose on_start failed must not handle a message"
    );
    assert_eq!(probe.produced(), 1, "Stop does not rebuild the state");
}

// (d) Restart waits `retry_after`

/// Given a process under Restart,
/// when a handler declares `Unavailable { retry_after }`,
/// then `on_stop` runs first, the producer and `on_start` are not called
/// before `retry_after` has passed (the state reads `Running` meanwhile), and
/// they are called once it has.
#[tokio::test(start_paused = true)]
async fn restart_rebuilds_only_after_retry_after() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, restart(5)).await;
    let declared_at = Instant::now();

    proxy
        .tell(Declare(FailKind::Unavailable(Some(RETRY_AFTER))))
        .await
        .expect("a running process accepts a tell");

    let stopped = probe.clone();
    wait_until("on_stop of the failed state", VIRTUAL_LIMIT, move || {
        stopped.stops() == 1
    })
    .await;
    tokio::time::sleep_until(declared_at + RETRY_AFTER - EARLY).await;
    assert_eq!(
        probe.produced(),
        1,
        "the producer must not be called before retry_after"
    );
    assert_eq!(
        probe.starts(),
        1,
        "on_start must not rerun before retry_after"
    );
    assert_eq!(
        proxy.state(),
        ProcessState::Running,
        "a process waiting out retry_after still reads Running"
    );

    let restarted = probe.clone();
    wait_until("on_start of the rebuilt state", VIRTUAL_LIMIT, move || {
        restarted.starts() == 2
    })
    .await;
    assert!(
        declared_at.elapsed() >= RETRY_AFTER,
        "the rebuild came {:?} after the failure, before retry_after",
        declared_at.elapsed()
    );
    assert_eq!(probe.produced(), 2, "the restart calls the producer once");
    proxy
        .ask(Ping)
        .await
        .expect("the rebuilt state handles messages");
}

/// Given a process under Restart allowing one restart, with no children, whose
/// first `on_start` declares `Unavailable { retry_after }`,
/// then the process reads `Starting` for the whole wait, since it never ran, and
/// reads `Running` once the rebuilt state has started.
#[tokio::test(start_paused = true)]
async fn a_process_waiting_out_retry_after_after_its_first_on_start_reads_starting() {
    let system = ProcessSystem::new().await;
    let probe = Probe::failing_on_start(None, vec![Some(FailKind::Unavailable(Some(RETRY_AFTER)))]);
    let declared_at = Instant::now();
    let proxy = spawn_started(&system, &probe, restart(1)).await;

    let stopped = probe.clone();
    wait_until("on_stop of the failed state", VIRTUAL_LIMIT, move || {
        stopped.stops() == 1
    })
    .await;
    tokio::time::sleep_until(declared_at + RETRY_AFTER - EARLY).await;
    assert_eq!(
        probe.produced(),
        1,
        "the producer must not be called before retry_after"
    );
    assert_eq!(
        proxy.state(),
        ProcessState::Starting,
        "a process that never ran must not read Running while it waits out retry_after"
    );

    let restarted = probe.clone();
    wait_until("on_start of the rebuilt state", VIRTUAL_LIMIT, move || {
        restarted.starts() == 2
    })
    .await;
    let running = proxy.clone();
    wait_until("the rebuilt state to run", VIRTUAL_LIMIT, move || {
        running.state() == ProcessState::Running
    })
    .await;
    proxy
        .ask(Ping)
        .await
        .expect("the rebuilt state handles messages");
}

// (e) Restarts used up

/// Given a watched process under Restart allowing one restart, which has
/// already restarted once,
/// when a handler declares `Unavailable { retry_after }` again,
/// then the watcher is told `Failed { at: Running, expected: true,
/// exhausted: true }` well before `retry_after`, and the producer is not
/// called again.
#[tokio::test(start_paused = true)]
async fn used_up_restarts_end_failed_exhausted_without_waiting() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, restart(1)).await;
    let received = watch(&system, proxy.pid()).await;
    proxy
        .tell(Declare(FailKind::Unavailable(None)))
        .await
        .expect("a running process accepts a tell");
    let restarted = probe.clone();
    wait_until("the one allowed restart", VIRTUAL_LIMIT, move || {
        restarted.starts() == 2
    })
    .await;
    let declared_at = Instant::now();

    proxy
        .tell(Declare(FailKind::Unavailable(Some(RETRY_AFTER))))
        .await
        .expect("a restarted process accepts a tell");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), VIRTUAL_LIMIT).await,
        failed(FailedAt::Running, true, true)
    );
    assert!(
        declared_at.elapsed() < RETRY_AFTER,
        "a process out of restarts must not wait retry_after; it ended {:?} after the failure",
        declared_at.elapsed()
    );
    assert_eq!(probe.produced(), 2, "no state is built past the limit");
}

/// Given a watched process under Restart allowing one restart, whose second
/// `on_start` declares `Unavailable`,
/// when a handler's failure uses the one restart,
/// then the failure of the rebuilt state's `on_start` is counted too, and the
/// watcher is told `Failed { at: Start, expected: true, exhausted: true }`.
#[tokio::test]
async fn a_failure_in_the_restarted_on_start_counts_toward_the_limit() {
    let system = ProcessSystem::new().await;
    let probe = Probe::failing_on_start(None, vec![None, Some(FailKind::Unavailable(None))]);
    let proxy = spawn_started(&system, &probe, restart(1)).await;
    let received = watch(&system, proxy.pid()).await;

    proxy
        .tell(Declare(FailKind::Unavailable(None)))
        .await
        .expect("a running process accepts a tell");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Start, true, true)
    );
    assert_eq!(probe.produced(), 2, "no state is built past the limit");
    assert_eq!(probe.starts(), 2);
}

// Corrupt under Restart

/// Given a process under Restart,
/// when a handler declares `Corrupt`,
/// then the state is rebuilt and the rebuilt state handles messages.
#[tokio::test]
async fn corrupt_under_restart_rebuilds_the_state() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, restart(5)).await;

    proxy
        .tell(Declare(FailKind::Corrupt))
        .await
        .expect("a running process accepts a tell");

    let restarted = probe.clone();
    wait_until("on_start of the rebuilt state", LIMIT, move || {
        restarted.starts() == 2
    })
    .await;
    assert_eq!(probe.produced(), 2, "Restart rebuilds a Corrupt state");
    proxy
        .ask(Ping)
        .await
        .expect("the rebuilt state handles messages");
}

// (f) Corrupt under Resume

/// Given a watched process under Resume,
/// when a handler declares `Corrupt`,
/// then the process is not resumed: the watcher is told `Failed { at: Running,
/// expected: false, exhausted: false }`.
#[tokio::test]
async fn corrupt_under_resume_ends_as_under_stop() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, SupervisionStrategy::Resume).await;
    let received = watch(&system, proxy.pid()).await;

    proxy
        .tell(Declare(FailKind::Corrupt))
        .await
        .expect("a running process accepts a tell");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Running, false, false)
    );
    assert_eq!(probe.produced(), 1, "Resume does not rebuild the state");
}

// (g) The reply goes out before the strategy applies

/// Given a watched process under Stop,
/// when an asked handler answers `Ok` and declares `Unavailable`,
/// then the asker gets the answer, and the process then ends `Failed`.
#[tokio::test]
async fn an_ok_answer_reaches_the_asker_even_when_the_handler_fails_the_process() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, SupervisionStrategy::Stop).await;
    let received = watch(&system, proxy.pid()).await;

    let answer = proxy.ask(AnswerAndDeclare).await;

    assert!(
        matches!(answer, Ok(ANSWER)),
        "the asker gets the handler's answer, got {answer:?}"
    );
    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Running, true, false)
    );
}

// (h) `stop()` during the `retry_after` wait

/// Given a watched process under Restart that is waiting out `retry_after`,
/// when it is told to stop,
/// then it ends `Stopped` at once, the producer is not called, and `on_stop`
/// does not run a second time.
#[tokio::test(start_paused = true)]
async fn stop_during_the_retry_after_wait_ends_stopped_without_rebuilding() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, restart(5)).await;
    let received = watch(&system, proxy.pid()).await;
    proxy
        .tell(Declare(FailKind::Unavailable(Some(RETRY_AFTER))))
        .await
        .expect("a running process accepts a tell");
    let stopped = probe.clone();
    wait_until("on_stop of the failed state", VIRTUAL_LIMIT, move || {
        stopped.stops() == 1
    })
    .await;
    let stop_sent_at = Instant::now();

    proxy
        .stop()
        .await
        .expect("a process waiting out retry_after accepts stop");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), VIRTUAL_LIMIT).await,
        TerminatedReason::Stopped
    );
    assert!(
        stop_sent_at.elapsed() < RETRY_AFTER,
        "stop must cut the wait short; the process ended {:?} after it",
        stop_sent_at.elapsed()
    );
    assert_eq!(
        probe.produced(),
        1,
        "a stopped wait must not rebuild the state"
    );
    assert_eq!(probe.starts(), 1, "a stopped wait must not rerun on_start");
    assert_eq!(probe.stops(), 1, "on_stop already ran for the failed state");
}

// (i) A failure in `on_stop`

/// Given a watched process under Restart whose `on_stop` declares `Corrupt`,
/// when it is told to stop,
/// then the strategy does not apply (no rebuild), and the watcher is told
/// `Failed { at: Stop, expected: false, exhausted: false }`.
#[tokio::test]
async fn a_failure_in_on_stop_turns_stopped_into_failed_stop() {
    let system = ProcessSystem::new().await;
    let probe = Probe::failing_on_stop(FailKind::Corrupt);
    let proxy = spawn_started(&system, &probe, restart(5)).await;
    let received = watch(&system, proxy.pid()).await;

    proxy.stop().await.expect("a running process accepts stop");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Stop, false, false)
    );
    assert_eq!(probe.produced(), 1, "a failure in on_stop must not restart");
    assert_eq!(probe.stops(), 1);
}

/// Given a watched process with an idle timeout whose `on_stop` declares
/// `Unavailable`,
/// when the idle timeout ends it,
/// then the watcher is told `Failed { at: Stop, expected: true,
/// exhausted: false }` instead of `Timeout`.
#[tokio::test(start_paused = true)]
async fn a_failure_in_on_stop_turns_timeout_into_failed_stop() {
    let system = ProcessSystem::new().await;
    let probe = Probe::failing_on_stop(FailKind::Unavailable(None));
    let proxy = system
        .spawn(
            subject_props(probe.clone(), SupervisionStrategy::Stop)
                .with_idle_timeout(IdleTimeout::After(RETRY_AFTER)),
        )
        .await;
    let started = probe.clone();
    wait_until("the first on_start", LIMIT, move || started.starts() >= 1).await;
    let received = watch(&system, proxy.pid()).await;

    assert_eq!(
        terminated_reason(&received, proxy.pid(), VIRTUAL_LIMIT).await,
        failed(FailedAt::Stop, true, false)
    );
    assert_eq!(probe.stops(), 1);
}

/// Given a watched process under Stop whose `on_stop` declares `Corrupt`,
/// when a handler declares `Unavailable`,
/// then the end the handler's failure decided stands: the watcher is told
/// `Failed { at: Running, expected: true, exhausted: false }`.
#[tokio::test]
async fn a_failure_in_on_stop_does_not_replace_an_end_that_is_already_failed() {
    let system = ProcessSystem::new().await;
    let probe = Probe::failing_on_stop(FailKind::Corrupt);
    let proxy = spawn_started(&system, &probe, SupervisionStrategy::Stop).await;
    let received = watch(&system, proxy.pid()).await;

    proxy
        .tell(Declare(FailKind::Unavailable(None)))
        .await
        .expect("a running process accepts a tell");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Running, true, false)
    );
    assert_eq!(probe.stops(), 1);
}

// (j) A user driver's `apply`

/// Given a watched process under Stop with a user driver,
/// when the driver's `apply` declares `Unavailable`,
/// then the strategy applies to it: the watcher is told `Failed { at: Running,
/// expected: true, exhausted: false }`.
#[tokio::test]
async fn a_failure_declared_by_a_user_driver_drives_the_strategy() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let (tx, rx) = mpsc::channel::<FailKind>(1);
    let proxy = system
        .spawn(
            subject_props(probe.clone(), SupervisionStrategy::Stop)
                .with_driver(DeclaringDriver { rx }),
        )
        .await;
    let started = probe.clone();
    wait_until("the first on_start", LIMIT, move || started.starts() >= 1).await;
    let received = watch(&system, proxy.pid()).await;

    tx.send(FailKind::Unavailable(None))
        .await
        .expect("the driver's channel is open while the process runs");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Running, true, false)
    );
    assert_eq!(probe.produced(), 1, "Stop does not rebuild the state");
}

// (k) The last declaration is taken

/// Given a watched process under Stop,
/// when one handler declares `Unavailable` and then `Corrupt`,
/// then the end is the last one's: `expected: false`.
#[tokio::test]
async fn the_last_declaration_wins_corrupt_after_unavailable() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, SupervisionStrategy::Stop).await;
    let received = watch(&system, proxy.pid()).await;

    proxy
        .tell(DeclareTwice(FailKind::Unavailable(None), FailKind::Corrupt))
        .await
        .expect("a running process accepts a tell");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Running, false, false)
    );
}

/// Given a watched process under Stop,
/// when one handler declares `Corrupt` and then `Unavailable`,
/// then the end is the last one's: `expected: true`.
#[tokio::test]
async fn the_last_declaration_wins_unavailable_after_corrupt() {
    let system = ProcessSystem::new().await;
    let probe = Probe::new();
    let proxy = spawn_started(&system, &probe, SupervisionStrategy::Stop).await;
    let received = watch(&system, proxy.pid()).await;

    proxy
        .tell(DeclareTwice(FailKind::Corrupt, FailKind::Unavailable(None)))
        .await
        .expect("a running process accepts a tell");

    assert_eq!(
        terminated_reason(&received, proxy.pid(), LIMIT).await,
        failed(FailedAt::Running, true, false)
    );
}
