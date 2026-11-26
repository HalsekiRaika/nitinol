//! Integration tests for a process whose hook or handler panics.
//!
//! A panic is the death of the process, and it is torn down through the same
//! path as any other termination. These tests pin down, for a handler that
//! panics:
//! - its watcher is told `Terminated { who: pid, why: Poisoned }`
//! - its proxy reads `Stopped`, and it has left the registry
//! - its `on_stop` is not called
//! - the children it spawned are stopped (their `on_stop` runs) and their own
//!   watchers are told they terminated
//! - a later `tell` fails and a later `ask` fails as `AskError::DeadLetter`
//! - a `SupervisionStrategy::Restart` is not applied to it
//!
//! - a child blocked on an `ask` the panicking handler never answers, or one
//!   the process had stashed, gets `ReplyDropped` and is stopped with it
//!
//! and, for `on_start` that panics, the watcher notification, `Stopped`, the
//! registry and the closed mailbox. A panic inside `on_stop` itself ends the
//! process as `Poisoned` without calling `on_stop` a second time.
//!
//! The stashed ask is released by the same teardown on a normal `Stop` too, so
//! a child blocked on it does not keep its parent from stopping.

use super::common;

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use tokio::sync::{Mutex, Notify};

use nitinol_runtime::error::{AskError, HandlerError, SendError};
use nitinol_runtime::ident::Pid;
use nitinol_runtime::process::{Driver, Process, ProcessContext, ProcessProxy, Receive};
use nitinol_runtime::{
    IdleTimeout, ProcessState, ProcessSystem, Props, SupervisionStrategy, Terminated,
    TerminatedReason,
};

use common::{wait_for_flag, wait_for_terminated, watcher_props, Barrier, WatchPid};

/// How long any one wait here may take before the test fails.
const LIMIT: Duration = Duration::from_secs(5);

async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn wait_until_unregistered(system: &ProcessSystem, pid: Pid) {
    let deadline = Instant::now() + LIMIT;
    while system.lookup(pid).await.is_some() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {pid} to leave the registry"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Waits up to `LIMIT` for `received` to be filled, without failing when it
/// is not: the caller asserts something that must hold either way, and only
/// needs the termination to have finished when there is one to wait for.
async fn settle_terminated(received: &Arc<Mutex<Option<Terminated>>>) {
    let deadline = Instant::now() + LIMIT;
    while received.lock().await.is_none() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn received_termination(received: &Arc<Mutex<Option<Terminated>>>) -> Terminated {
    received
        .lock()
        .await
        .clone()
        .expect("a Terminated notification was just waited for")
}

/// A watcher of `pid` that has registered its watch by the time this returns.
async fn watch(system: &ProcessSystem, pid: Pid) -> Arc<Mutex<Option<Terminated>>> {
    let received = Arc::new(Mutex::new(None));
    let watcher = system
        .spawn(watcher_props(received.clone(), IdleTimeout::Persistent))
        .await;
    watcher
        .ask(WatchPid { pid })
        .await
        .expect("the watcher accepts a watch request");
    watcher
        .ask(Barrier)
        .await
        .expect("the watcher answers a barrier");
    received
}

/// A point a hook stops at until the test lets it through.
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

    /// Lets the one holder through, or the next one to arrive if none is
    /// waiting yet.
    fn open(&self) {
        self.release.notify_one();
    }
}

// A process whose handler panics

/// Makes the handler panic.
struct Boom;

/// Asks the process to spawn a child and answer its pid.
struct SpawnChild;

struct Ping;

#[derive(Clone, Default)]
struct Observed {
    starts: Arc<AtomicU32>,
    stopped: Arc<AtomicBool>,
    child_stopped: Arc<AtomicBool>,
}

struct Panicking {
    observed: Observed,
}

impl Process for Panicking {
    async fn on_start(&mut self, _ctx: &mut ProcessContext<Self>) {
        self.observed.starts.fetch_add(1, Ordering::SeqCst);
    }

    async fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) {
        self.observed.stopped.store(true, Ordering::SeqCst);
    }
}

impl Receive<Boom> for Panicking {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        _: Boom,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        panic!("the fixture handler panics on purpose");
    }
}

impl Receive<SpawnChild> for Panicking {
    type Response = Pid;
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        _: SpawnChild,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<Pid, std::convert::Infallible> {
        let stopped = self.observed.child_stopped.clone();
        let child = ctx
            .spawn_child(
                Props::new(move || Child {
                    stopped: stopped.clone(),
                })
                .with_idle_timeout(IdleTimeout::Persistent),
            )
            .await;
        Ok(child.pid())
    }
}

impl Receive<Ping> for Panicking {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        _: Ping,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        Ok(())
    }
}

struct Child {
    stopped: Arc<AtomicBool>,
}

impl Process for Child {
    async fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

fn panicking_props(observed: &Observed) -> Props<Panicking> {
    let observed = observed.clone();
    Props::new(move || Panicking {
        observed: observed.clone(),
    })
    .with_idle_timeout(IdleTimeout::Persistent)
}

#[tokio::test]
async fn a_handler_panic_tells_the_watcher_the_process_was_poisoned() {
    // Given: a running process with a watcher
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(panicking_props(&Observed::default())).await;
    let pid = proxy.pid();
    let received = watch(&system, pid).await;

    // When: its handler panics
    proxy
        .tell(Boom)
        .await
        .expect("a running process accepts a tell");

    // Then: the watcher is told the process terminated as poisoned
    wait_for_terminated(&received).await;
    let terminated = received_termination(&received).await;
    assert_eq!(terminated.who, pid);
    assert_eq!(terminated.why, TerminatedReason::Poisoned);
}

#[tokio::test]
async fn a_handler_panic_leaves_the_process_stopped() {
    // Given: a running process
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(panicking_props(&Observed::default())).await;
    let observer = proxy.clone();

    // When: its handler panics
    proxy
        .tell(Boom)
        .await
        .expect("a running process accepts a tell");

    // Then: its proxy reads Stopped
    wait_until("the panicked process to read Stopped", || {
        observer.state() == ProcessState::Stopped
    })
    .await;
}

#[tokio::test]
async fn a_handler_panic_removes_the_process_from_the_registry() {
    // Given: a running, registered process
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(panicking_props(&Observed::default())).await;
    let pid = proxy.pid();
    assert!(system.lookup(pid).await.is_some());

    // When: its handler panics
    proxy
        .tell(Boom)
        .await
        .expect("a running process accepts a tell");

    // Then: it leaves the registry
    wait_until_unregistered(&system, pid).await;
}

#[tokio::test]
async fn a_handler_panic_does_not_call_on_stop() {
    // Given: a running process with a watcher
    let system = ProcessSystem::new().await;
    let observed = Observed::default();
    let proxy = system.spawn(panicking_props(&observed)).await;
    let received = watch(&system, proxy.pid()).await;

    // When: its handler panics, and the process has finished terminating
    proxy
        .tell(Boom)
        .await
        .expect("a running process accepts a tell");
    settle_terminated(&received).await;

    // Then: on_stop was never called
    assert!(
        !observed.stopped.load(Ordering::SeqCst),
        "a process that panicked must not have its on_stop called"
    );
}

#[tokio::test]
async fn a_handler_panic_stops_the_children_and_tells_their_watchers() {
    // Given: a running process with a child, and a watcher of that child
    let system = ProcessSystem::new().await;
    let observed = Observed::default();
    let proxy = system.spawn(panicking_props(&observed)).await;
    let child = proxy
        .ask(SpawnChild)
        .await
        .expect("a running process spawns a child");
    let child_received = watch(&system, child).await;

    // When: the parent's handler panics
    proxy
        .tell(Boom)
        .await
        .expect("a running process accepts a tell");

    // Then: the child's watcher is told the child stopped
    wait_for_terminated(&child_received).await;
    let terminated = received_termination(&child_received).await;
    assert_eq!(terminated.who, child);
    assert_eq!(terminated.why, TerminatedReason::Stopped);

    // And: the child was stopped through its on_stop, and left the registry
    assert!(
        observed.child_stopped.load(Ordering::SeqCst),
        "the child of a panicked process is stopped with its on_stop"
    );
    wait_until_unregistered(&system, child).await;
}

#[tokio::test]
async fn after_a_handler_panic_tell_fails_and_ask_is_a_dead_letter() {
    // Given: a running process whose handler panicked while answering an ask
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(panicking_props(&Observed::default())).await;
    let pid = proxy.pid();
    let panicked = tokio::time::timeout(LIMIT, proxy.ask(Boom))
        .await
        .expect("an ask whose handler panics does not wait for a reply");
    assert!(
        matches!(panicked, Err(AskError::ReplyDropped)),
        "an ask whose handler panicked returns ReplyDropped, got {panicked:?}"
    );

    // When: a tell is sent to it
    let told = proxy.tell(Ping).await;

    // Then: it is refused
    assert!(
        matches!(told, Err(SendError)),
        "a tell to a panicked process must fail, got {told:?}"
    );

    // When: an ask is sent to it
    let asked = tokio::time::timeout(LIMIT, proxy.ask(Ping))
        .await
        .expect("an ask to a panicked process must not wait for a reply");

    // Then: it fails as a dead letter addressed to the process
    match asked {
        Err(AskError::DeadLetter { destination }) => assert_eq!(destination, pid),
        other => panic!("expected AskError::DeadLetter {{ destination: {pid} }}, got {other:?}"),
    }
}

#[tokio::test]
async fn a_handler_panic_is_not_restarted_by_a_restart_strategy() {
    // Given: a running process supervised by Restart, with a watcher
    let system = ProcessSystem::new().await;
    let observed = Observed::default();
    let proxy = system
        .spawn(panicking_props(&observed).with_supervision_strategy(
            SupervisionStrategy::restart(5, Duration::from_secs(10)).expect("valid restart config"),
        ))
        .await;
    let received = watch(&system, proxy.pid()).await;

    // When: its handler panics
    proxy
        .tell(Boom)
        .await
        .expect("a running process accepts a tell");

    // Then: it terminates as poisoned instead of restarting
    wait_for_terminated(&received).await;
    assert_eq!(
        received_termination(&received).await.why,
        TerminatedReason::Poisoned
    );

    // And: on_start ran only for the first start
    assert_eq!(observed.starts.load(Ordering::SeqCst), 1);
}

// A process whose on_start panics

struct PanicOnStart {
    gate: Gate,
    panicking: Arc<AtomicBool>,
}

impl Process for PanicOnStart {
    async fn on_start(&mut self, _ctx: &mut ProcessContext<Self>) {
        self.gate.pass().await;
        self.panicking.store(true, Ordering::SeqCst);
        panic!("the fixture on_start panics on purpose");
    }
}

impl Receive<Ping> for PanicOnStart {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        _: Ping,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        Ok(())
    }
}

/// A process held in `on_start` until `gate` opens, which then panics.
fn panic_on_start_props(gate: &Gate, panicking: &Arc<AtomicBool>) -> Props<PanicOnStart> {
    let gate = gate.clone();
    let panicking = panicking.clone();
    Props::new(move || PanicOnStart {
        gate: gate.clone(),
        panicking: panicking.clone(),
    })
    .with_idle_timeout(IdleTimeout::Persistent)
}

#[tokio::test]
async fn an_on_start_panic_tells_the_watcher_the_process_was_poisoned() {
    // Given: a process held in on_start, with a watcher
    let system = ProcessSystem::new().await;
    let gate = Gate::default();
    let proxy = system
        .spawn(panic_on_start_props(
            &gate,
            &Arc::new(AtomicBool::new(false)),
        ))
        .await;
    let pid = proxy.pid();
    let received = watch(&system, pid).await;

    // When: on_start panics
    gate.open();

    // Then: the watcher is told the process terminated as poisoned
    wait_for_terminated(&received).await;
    let terminated = received_termination(&received).await;
    assert_eq!(terminated.who, pid);
    assert_eq!(terminated.why, TerminatedReason::Poisoned);
}

#[tokio::test]
async fn an_on_start_panic_leaves_the_process_stopped() {
    // Given: a process held in on_start
    let system = ProcessSystem::new().await;
    let gate = Gate::default();
    let proxy = system
        .spawn(panic_on_start_props(
            &gate,
            &Arc::new(AtomicBool::new(false)),
        ))
        .await;
    let observer = proxy.clone();

    // When: on_start panics
    gate.open();

    // Then: its proxy reads Stopped
    wait_until("the panicked process to read Stopped", || {
        observer.state() == ProcessState::Stopped
    })
    .await;
}

#[tokio::test]
async fn an_on_start_panic_removes_the_process_from_the_registry() {
    // Given: a process held in on_start
    let system = ProcessSystem::new().await;
    let gate = Gate::default();
    let proxy = system
        .spawn(panic_on_start_props(
            &gate,
            &Arc::new(AtomicBool::new(false)),
        ))
        .await;
    let pid = proxy.pid();
    assert!(system.lookup(pid).await.is_some());

    // When: on_start panics
    gate.open();

    // Then: it leaves the registry
    wait_until_unregistered(&system, pid).await;
}

#[tokio::test]
async fn after_an_on_start_panic_tell_fails_and_ask_is_a_dead_letter() {
    // Given: a process whose on_start has panicked
    let system = ProcessSystem::new().await;
    let gate = Gate::default();
    let panicking = Arc::new(AtomicBool::new(false));
    let proxy = system.spawn(panic_on_start_props(&gate, &panicking)).await;
    let pid = proxy.pid();
    gate.open();
    wait_for_flag(&panicking).await;

    // When: a tell is sent to it
    let told = proxy.tell(Ping).await;

    // Then: it is refused
    assert!(
        matches!(told, Err(SendError)),
        "a tell to a panicked process must fail, got {told:?}"
    );

    // When: an ask is sent to it
    let asked = tokio::time::timeout(LIMIT, proxy.ask(Ping))
        .await
        .expect("an ask to a panicked process must not wait for a reply");

    // Then: it fails as a dead letter addressed to the process
    match asked {
        Err(AskError::DeadLetter { destination }) => assert_eq!(destination, pid),
        other => panic!("expected AskError::DeadLetter {{ destination: {pid} }}, got {other:?}"),
    }
}

// A process whose on_stop panics

struct PanicOnStop {
    on_stop_calls: Arc<AtomicU32>,
}

impl Process for PanicOnStop {
    async fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) {
        self.on_stop_calls.fetch_add(1, Ordering::SeqCst);
        panic!("the fixture on_stop panics on purpose");
    }
}

#[tokio::test]
async fn an_on_stop_panic_ends_the_process_as_poisoned_without_a_second_on_stop() {
    // Given: a running process whose on_stop panics, with a watcher
    let system = ProcessSystem::new().await;
    let on_stop_calls = Arc::new(AtomicU32::new(0));
    let proxy = system
        .spawn(
            Props::new({
                let calls = on_stop_calls.clone();
                move || PanicOnStop {
                    on_stop_calls: calls.clone(),
                }
            })
            .with_idle_timeout(IdleTimeout::Persistent),
        )
        .await;
    let pid = proxy.pid();
    let received = watch(&system, pid).await;

    // When: it is stopped, and on_stop panics
    proxy
        .stop()
        .await
        .expect("a running process accepts a stop");

    // Then: the watcher is told the process terminated as poisoned
    wait_for_terminated(&received).await;
    let terminated = received_termination(&received).await;
    assert_eq!(terminated.who, pid);
    assert_eq!(terminated.why, TerminatedReason::Poisoned);

    // And: on_stop ran once, and the process left the registry
    assert_eq!(on_stop_calls.load(Ordering::SeqCst), 1);
    wait_until_unregistered(&system, pid).await;
}

// A parent whose child is blocked on an ask the parent never answers

/// Parks the in-flight message in the stash instead of answering it.
struct Park;

/// What the child asks its parent, from inside its own `apply`.
#[derive(Clone, Copy)]
enum ChildRequest {
    /// The parent's handler panics on it.
    Boom,
    /// The parent stashes it, so the parent holds its reply channel.
    Park,
}

type ChildOutcome = Arc<StdMutex<Option<Result<(), AskError<Infallible>>>>>;

const FIXTURE_LOCK: &str = "a fixture lock guards only a read or a write, so no holder panics";

#[derive(Clone, Default)]
struct ChildAsk {
    go: Arc<Notify>,
    asking: Arc<AtomicBool>,
    outcome: ChildOutcome,
    child: Arc<StdMutex<Option<Pid>>>,
    child_stopped: Arc<AtomicBool>,
}

struct HoldingParent {
    fixture: ChildAsk,
    request: ChildRequest,
}

impl Process for HoldingParent {
    async fn on_start(&mut self, ctx: &mut ProcessContext<Self>) {
        let asker = ParentAsker {
            parent: ctx.self_proxy().clone(),
            request: self.request,
            go: self.fixture.go.clone(),
            asked: false,
            asking: self.fixture.asking.clone(),
            outcome: self.fixture.outcome.clone(),
        };
        let stopped = self.fixture.child_stopped.clone();
        let child = ctx
            .spawn_child(
                Props::new(move || AskingChild {
                    stopped: stopped.clone(),
                })
                .with_idle_timeout(IdleTimeout::Persistent)
                .with_driver(asker),
            )
            .await;
        *self.fixture.child.lock().expect(FIXTURE_LOCK) = Some(child.pid());
    }
}

impl Receive<Boom> for HoldingParent {
    type Response = ();
    type Error = Infallible;
    async fn recv(&mut self, _: Boom, _ctx: &mut ProcessContext<Self>) -> Result<(), Infallible> {
        panic!("the fixture handler panics on purpose");
    }
}

impl Receive<Park> for HoldingParent {
    type Response = ();
    type Error = Infallible;
    async fn recv(&mut self, _: Park, ctx: &mut ProcessContext<Self>) -> Result<(), Infallible> {
        ctx.stash(Park)
            .await
            .expect("the stash has room for one message");
        Ok(())
    }
}

impl Receive<Ping> for HoldingParent {
    type Response = ();
    type Error = Infallible;
    async fn recv(&mut self, _: Ping, _ctx: &mut ProcessContext<Self>) -> Result<(), Infallible> {
        Ok(())
    }
}

struct AskingChild {
    stopped: Arc<AtomicBool>,
}

impl Process for AskingChild {
    async fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// Asks the parent once, from inside `apply`, when the test says go.
struct ParentAsker {
    parent: ProcessProxy<HoldingParent>,
    request: ChildRequest,
    go: Arc<Notify>,
    asked: bool,
    asking: Arc<AtomicBool>,
    outcome: ChildOutcome,
}

impl Driver<AskingChild> for ParentAsker {
    type Event = ();

    async fn next(&mut self) -> Option<()> {
        if self.asked {
            std::future::pending::<()>().await;
        }
        self.go.notified().await;
        self.asked = true;
        Some(())
    }

    async fn apply(
        &mut self,
        _state: &mut AskingChild,
        _ctx: &mut ProcessContext<AskingChild>,
        _ev: (),
    ) -> Result<(), HandlerError> {
        let mut ask: Pin<Box<dyn Future<Output = Result<(), AskError<Infallible>>> + Send + '_>> =
            match self.request {
                ChildRequest::Boom => Box::pin(self.parent.ask(Boom)),
                ChildRequest::Park => Box::pin(self.parent.ask(Park)),
            };
        // The first poll puts the ask in the parent's mailbox and parks on the
        // reply, so once `asking` is seen the ask is queued, not about to be.
        let first = std::future::poll_fn(|cx| Poll::Ready(ask.as_mut().poll(cx))).await;
        self.asking.store(true, Ordering::SeqCst);
        let outcome = match first {
            Poll::Ready(outcome) => outcome,
            Poll::Pending => ask.await,
        };
        *self.outcome.lock().expect(FIXTURE_LOCK) = Some(outcome);
        Ok(())
    }

    fn supports_idle_timeout(&self) -> bool {
        false
    }
}

fn holding_parent_props(fixture: &ChildAsk, request: ChildRequest) -> Props<HoldingParent> {
    let fixture = fixture.clone();
    Props::new(move || HoldingParent {
        fixture: fixture.clone(),
        request,
    })
    .with_idle_timeout(IdleTimeout::Persistent)
}

/// Spawns a parent and its child, with a watcher on each, before the child asks.
async fn spawn_watched_parent_and_child(
    system: &ProcessSystem,
    fixture: &ChildAsk,
    request: ChildRequest,
) -> (
    ProcessProxy<HoldingParent>,
    Pid,
    Arc<Mutex<Option<Terminated>>>,
    Arc<Mutex<Option<Terminated>>>,
) {
    let parent = system.spawn(holding_parent_props(fixture, request)).await;
    let slot = fixture.child.clone();
    wait_until("the parent to spawn its child", || {
        slot.lock().expect(FIXTURE_LOCK).is_some()
    })
    .await;
    let child = fixture
        .child
        .lock()
        .expect(FIXTURE_LOCK)
        .expect("the child pid was just seen");
    let parent_received = watch(system, parent.pid()).await;
    let child_received = watch(system, child).await;
    (parent, child, parent_received, child_received)
}

/// The parent died poisoned, its child's ask was dropped, and both are gone.
async fn assert_parent_and_child_torn_down(
    system: &ProcessSystem,
    fixture: &ChildAsk,
    parent: Pid,
    child: Pid,
    parent_received: &Arc<Mutex<Option<Terminated>>>,
    child_received: &Arc<Mutex<Option<Terminated>>>,
) {
    wait_for_terminated(parent_received).await;
    let terminated = received_termination(parent_received).await;
    assert_eq!(terminated.who, parent);
    assert_eq!(terminated.why, TerminatedReason::Poisoned);

    wait_for_terminated(child_received).await;
    let terminated = received_termination(child_received).await;
    assert_eq!(terminated.who, child);
    assert_eq!(terminated.why, TerminatedReason::Stopped);

    let outcome = fixture.outcome.lock().expect(FIXTURE_LOCK).take();
    assert!(
        matches!(outcome, Some(Err(AskError::ReplyDropped))),
        "the child's ask must end as ReplyDropped, got {outcome:?}"
    );
    assert!(
        fixture.child_stopped.load(Ordering::SeqCst),
        "the child is stopped through its on_stop"
    );
    wait_until_unregistered(system, parent).await;
    wait_until_unregistered(system, child).await;
}

#[tokio::test]
async fn a_handler_panic_drops_the_ask_its_child_is_waiting_on() {
    // Given: a parent and a child, each watched, before the child asks
    let system = ProcessSystem::new().await;
    let fixture = ChildAsk::default();
    let (parent, child, parent_received, child_received) =
        spawn_watched_parent_and_child(&system, &fixture, ChildRequest::Boom).await;

    // When: the child asks the parent a message whose handler panics
    fixture.go.notify_one();

    // Then: the parent ends poisoned, the child's ask is dropped, and both end
    assert_parent_and_child_torn_down(
        &system,
        &fixture,
        parent.pid(),
        child,
        &parent_received,
        &child_received,
    )
    .await;
}

#[tokio::test]
async fn a_handler_panic_drops_the_stashed_ask_its_child_is_waiting_on() {
    // Given: a parent and a child, each watched
    let system = ProcessSystem::new().await;
    let fixture = ChildAsk::default();
    let (parent, child, parent_received, child_received) =
        spawn_watched_parent_and_child(&system, &fixture, ChildRequest::Park).await;

    // And: the child's ask has been stashed by the parent
    fixture.go.notify_one();
    let asking = fixture.asking.clone();
    wait_until("the child to be asking its parent", move || {
        asking.load(Ordering::SeqCst)
    })
    .await;
    parent
        .ask(Ping)
        .await
        .expect("the parent answers a ping queued behind the stashed ask");

    // When: another handler of the parent panics
    parent
        .tell(Boom)
        .await
        .expect("a running process accepts a tell");

    // Then: the parent ends poisoned, the stashed ask is dropped, and both end
    assert_parent_and_child_torn_down(
        &system,
        &fixture,
        parent.pid(),
        child,
        &parent_received,
        &child_received,
    )
    .await;
}

#[tokio::test]
async fn a_stop_drops_the_stashed_ask_its_child_is_waiting_on() {
    // Given: a parent and a child, each watched
    let system = ProcessSystem::new().await;
    let fixture = ChildAsk::default();
    let (parent, child, parent_received, child_received) =
        spawn_watched_parent_and_child(&system, &fixture, ChildRequest::Park).await;

    // And: the child's ask has been stashed by the parent
    fixture.go.notify_one();
    let asking = fixture.asking.clone();
    wait_until("the child to be asking its parent", move || {
        asking.load(Ordering::SeqCst)
    })
    .await;
    parent
        .ask(Ping)
        .await
        .expect("the parent answers a ping queued behind the stashed ask");

    // When: the parent is stopped normally
    parent
        .stop()
        .await
        .expect("a running process accepts a stop");

    // Then: the parent ends stopped, not poisoned
    wait_for_terminated(&parent_received).await;
    let terminated = received_termination(&parent_received).await;
    assert_eq!(terminated.who, parent.pid());
    assert_eq!(terminated.why, TerminatedReason::Stopped);

    // And: the child's stashed ask is dropped, and the child is stopped with it
    wait_for_terminated(&child_received).await;
    let terminated = received_termination(&child_received).await;
    assert_eq!(terminated.who, child);
    assert_eq!(terminated.why, TerminatedReason::Stopped);

    let outcome = fixture.outcome.lock().expect(FIXTURE_LOCK).take();
    assert!(
        matches!(outcome, Some(Err(AskError::ReplyDropped))),
        "the child's stashed ask must end as ReplyDropped, got {outcome:?}"
    );
    assert!(
        fixture.child_stopped.load(Ordering::SeqCst),
        "the child is stopped through its on_stop"
    );

    // And: both have left the registry
    wait_until_unregistered(&system, parent.pid()).await;
    wait_until_unregistered(&system, child).await;
}
