//! `Shutdown` for `ProcessSystem`: stop every process of a system, and refuse
//! every spawn once its registry has closed.
//!
//! ```gherkin
//!   Scenario: shutdown stops every process
//!     Given three top-level processes, one of which has a child
//!     When the system is shut down
//!     Then all four ran on_stop, none is registered, and the system is Stopped
//!
//!   Scenario: a child is stopped by its parent, not by shutdown
//!     Given a top-level process with a child, whose on_stop yields
//!     When the system is shut down
//!     Then the parent's on_stop finishes before the child's starts
//!
//!   Scenario: shutdown with a timeout hands back what is still registered
//!     Given a process whose on_stop waits for a release
//!     When shutdown_with_timeout runs out
//!     Then it reports that pid alone, the process is still registered, and the
//!          system is ShuttingDown
//!     And once released, shutdown returns and the system is Stopped
//!
//!   Scenario: a dead letter sent from on_stop is not lost
//!     Given a top-level process whose on_stop tells a stopped process
//!     When the system is shut down
//!     Then by the time shutdown returns the dead-letter process has logged it
//!
//!   Scenario: a dead letter still queued when shutdown begins is not lost
//!     Given a dead letter sent to the dead-letter process, which has not run
//!           since
//!     When the system is shut down
//!     Then by the time shutdown returns the dead-letter process has logged it
//!
//!   Scenario: an ask in flight when shutdown begins still gets its reply
//!   Scenario: a spawn after shutdown returns a process that never started
//!   Scenario: spawn_resident after shutdown returns a stopped process
//!   Scenario: a spawn from on_stop during shutdown is refused
//!   Scenario: a StreamProps after shutdown is Ok with a stopped process
//!   Scenario: the system state moves Running -> ShuttingDown -> Stopped
//!   Scenario: two clones shutting down at once both return
//!   Scenario: a shutdown after a finished shutdown returns
//!   Scenario: a system with nothing spawned shuts down
//! ```
//!
//! Every wait on a shutdown is bounded by `LIMIT`, so a shutdown that never
//! returns fails the test instead of hanging the binary.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use tracing::Level;

use nitinol_runtime::error::{AskError, ShutdownTimeout};
use nitinol_runtime::ident::{Pid, ProcessName};
use nitinol_runtime::process::{Process, ProcessContext, ProcessProxy, Receive};
use nitinol_runtime::{
    ProcessState, ProcessSystem, Props, Resident, Shutdown, StreamProps, SystemState,
};

use super::common::{test_props, tracked_state, Increment, TrackedProcess};
use crate::capture::Capture;

/// How long any one wait here may take before the test fails.
const LIMIT: Duration = Duration::from_secs(5);

/// The interval of the test-side polls below. Only the test polls; the
/// system under test is never waited on this way.
const POLL: Duration = Duration::from_millis(5);

const ORDER_LOCK: &str = "the order log guards only pushes and reads, so no holder panics";

const SLOT_LOCK: &str = "the slot guards only stores and reads, so no holder panics";

// Waits

async fn within<T>(what: &str, fut: impl Future<Output = T>) -> T {
    tokio::time::timeout(LIMIT, fut)
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(POLL).await;
    }
}

/// Lets every task that is ready on this current-thread runtime run once.
///
/// A process task spawned by a refused spawn would run its `on_start` on its
/// first poll, so after this its absence is an observation, not a guess.
async fn let_ready_tasks_run() {
    tokio::task::yield_now().await;
}

// Fixtures

/// A process with a child it spawns in `on_start`. Each records its `on_stop`.
struct Parent {
    stopped: Arc<AtomicBool>,
    child_stopped: Arc<AtomicBool>,
    child: Option<Pid>,
}

impl Process for Parent {
    async fn on_start(&mut self, ctx: &mut ProcessContext<Self>) {
        let (started, _, counter) = tracked_state();
        let child = ctx
            .spawn_child(test_props(started, self.child_stopped.clone(), counter))
            .await;
        self.child = Some(child.pid());
    }

    fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) -> impl Future<Output = ()> + Send {
        self.stopped.store(true, Ordering::SeqCst);
        async {}
    }
}

/// Asks a `Parent` for the pid of its child.
struct ChildPid;

impl Receive<ChildPid> for Parent {
    type Response = Pid;
    type Error = std::convert::Infallible;

    async fn recv(
        &mut self,
        _: ChildPid,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<Pid, std::convert::Infallible> {
        Ok(self
            .child
            .expect("on_start spawns the child before any message is handled"))
    }
}

type OrderLog = Arc<Mutex<Vec<&'static str>>>;

/// A parent whose `on_stop` yields before it records itself, so a child that
/// was stopped at the same time would record itself first.
struct YieldingParent {
    order: OrderLog,
}

impl Process for YieldingParent {
    async fn on_start(&mut self, ctx: &mut ProcessContext<Self>) {
        let order = self.order.clone();
        ctx.spawn_child(Props::new(move || RecordingChild {
            order: order.clone(),
        }))
        .await;
    }

    async fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) {
        tokio::task::yield_now().await;
        self.order.lock().expect(ORDER_LOCK).push("parent");
    }
}

struct RecordingChild {
    order: OrderLog,
}

impl Process for RecordingChild {
    fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) -> impl Future<Output = ()> + Send {
        self.order.lock().expect(ORDER_LOCK).push("child");
        async {}
    }
}

/// A process whose `on_stop` announces itself on `entered`, then waits until
/// `release` is notified.
struct Lingering {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl Process for Lingering {
    async fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) {
        self.entered.notify_one();
        self.release.notified().await;
    }
}

fn lingering_props(entered: Arc<Notify>, release: Arc<Notify>) -> Props<Lingering> {
    Props::new(move || Lingering {
        entered: entered.clone(),
        release: release.clone(),
    })
}

/// A process whose handler for `Hold` announces itself on `entered`, then
/// waits until `release` is notified before it replies.
struct Holder {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl Process for Holder {}

struct Hold;

const HELD_REPLY: u32 = 42;

impl Receive<Hold> for Holder {
    type Response = u32;
    type Error = std::convert::Infallible;

    async fn recv(
        &mut self,
        _: Hold,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<u32, std::convert::Infallible> {
        self.entered.notify_one();
        self.release.notified().await;
        Ok(HELD_REPLY)
    }
}

/// A process that is stopped before the test begins, so every message sent to
/// it becomes a dead letter.
struct Ghost;

impl Process for Ghost {}

/// Sent many times to one ghost, so the dead-letter mailbox has a backlog
/// when the last user process leaves.
struct Filler;

/// Sent once, last, to another ghost; the dead letter the test looks for.
struct LastWords;

impl Receive<Filler> for Ghost {
    type Response = ();
    type Error = std::convert::Infallible;

    async fn recv(
        &mut self,
        _: Filler,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        Ok(())
    }
}

impl Receive<LastWords> for Ghost {
    type Response = ();
    type Error = std::convert::Infallible;

    async fn recv(
        &mut self,
        _: LastWords,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        Ok(())
    }
}

/// More fillers than the dead-letter mailbox and the dead-letter stream's
/// mailbox hold together, so the dead-letter process is still draining when
/// the last user process leaves the registry.
const FILLERS: usize = 256;

/// A top-level process whose `on_stop` tells `FILLERS` fillers to one ghost
/// and then the last words to another.
struct Mourner {
    filled: ProcessProxy<Ghost>,
    last: ProcessProxy<Ghost>,
}

impl Process for Mourner {
    async fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) {
        for _ in 0..FILLERS {
            let _ = self.filled.tell(Filler).await;
        }
        let _ = self.last.tell(LastWords).await;
    }
}

/// What a spawn made from inside `on_stop` handed back.
#[derive(Clone, Copy)]
struct Refused {
    pid: Pid,
    state: ProcessState,
}

type RefusedSlot = Arc<Mutex<Option<Refused>>>;

/// A top-level process whose `on_stop` spawns a top-level process through a
/// clone of the system, and a child through its own context.
struct LateSpawner {
    system: ProcessSystem,
    via_system: RefusedSlot,
    via_system_started: Arc<AtomicBool>,
    via_child: RefusedSlot,
    via_child_started: Arc<AtomicBool>,
}

impl Process for LateSpawner {
    async fn on_stop(&mut self, ctx: &mut ProcessContext<Self>) {
        let (_, stopped, counter) = tracked_state();
        let top = self
            .system
            .spawn(test_props(
                self.via_system_started.clone(),
                stopped,
                counter,
            ))
            .await;
        *self.via_system.lock().expect(SLOT_LOCK) = Some(Refused {
            pid: top.pid(),
            state: top.state(),
        });

        let (_, stopped, counter) = tracked_state();
        let child = ctx
            .spawn_child(test_props(self.via_child_started.clone(), stopped, counter))
            .await;
        *self.via_child.lock().expect(SLOT_LOCK) = Some(Refused {
            pid: child.pid(),
            state: child.state(),
        });
    }
}

/// A top-level process whose `on_stop` reads the state of the system.
struct StateReader {
    system: ProcessSystem,
    seen: Arc<Mutex<Option<SystemState>>>,
}

impl Process for StateReader {
    fn on_stop(&mut self, _ctx: &mut ProcessContext<Self>) -> impl Future<Output = ()> + Send {
        *self.seen.lock().expect(SLOT_LOCK) = Some(self.system.state());
        async {}
    }
}

static NEVER_STARTED_RESIDENT_STARTED: AtomicBool = AtomicBool::new(false);

/// A resident first asked for after shutdown.
struct NeverStartedResident;

impl Process for NeverStartedResident {
    fn on_start(&mut self, _ctx: &mut ProcessContext<Self>) -> impl Future<Output = ()> + Send {
        NEVER_STARTED_RESIDENT_STARTED.store(true, Ordering::SeqCst);
        async {}
    }
}

impl Resident for NeverStartedResident {
    fn props() -> Props<Self> {
        Props::new(|| NeverStartedResident)
    }
}

impl Receive<Increment> for NeverStartedResident {
    type Response = ();
    type Error = std::convert::Infallible;

    async fn recv(
        &mut self,
        _: Increment,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        Ok(())
    }
}

/// A resident started before shutdown.
struct EarlyResident;

impl Process for EarlyResident {}

impl Resident for EarlyResident {
    fn props() -> Props<Self> {
        Props::new(|| EarlyResident)
    }
}

fn tracked_props() -> (Props<TrackedProcess>, Arc<AtomicBool>, Arc<AtomicBool>) {
    let (started, stopped, counter) = tracked_state();
    (
        test_props(started.clone(), stopped.clone(), counter),
        started,
        stopped,
    )
}

// (a) Every process stops

#[tokio::test]
async fn shutdown_stops_every_process_and_leaves_the_system_stopped() {
    // Given: three top-level processes, one of which has a child
    let system = ProcessSystem::new().await;
    let (first_props, _, first_stopped) = tracked_props();
    let (second_props, _, second_stopped) = tracked_props();
    let first = system.spawn(first_props).await;
    let second = system.spawn(second_props).await;
    let parent_stopped = Arc::new(AtomicBool::new(false));
    let child_stopped = Arc::new(AtomicBool::new(false));
    let parent = {
        let parent_stopped = parent_stopped.clone();
        let child_stopped = child_stopped.clone();
        system
            .spawn(Props::new(move || Parent {
                stopped: parent_stopped.clone(),
                child_stopped: child_stopped.clone(),
                child: None,
            }))
            .await
    };
    let child = parent
        .ask(ChildPid)
        .await
        .expect("a running parent answers with its child's pid");
    assert!(
        system.lookup(child).await.is_some(),
        "the child is running before the shutdown"
    );

    // When: the system is shut down
    within("shutdown", system.shutdown()).await;

    // Then: all four ran on_stop
    assert!(first_stopped.load(Ordering::SeqCst), "first on_stop ran");
    assert!(second_stopped.load(Ordering::SeqCst), "second on_stop ran");
    assert!(parent_stopped.load(Ordering::SeqCst), "parent on_stop ran");
    assert!(child_stopped.load(Ordering::SeqCst), "child on_stop ran");

    // And: none of the four is registered
    for (what, pid) in [
        ("first", first.pid()),
        ("second", second.pid()),
        ("parent", parent.pid()),
        ("child", child),
    ] {
        assert!(
            system.lookup(pid).await.is_none(),
            "the {what} process must have left the registry by the time \
             shutdown returns"
        );
    }

    // And: the system has stopped, the dead-letter processes included
    assert_eq!(system.state(), SystemState::Stopped);
}

#[tokio::test]
async fn shutdown_leaves_a_child_to_be_stopped_by_its_parent() {
    // Given: a top-level process with a child, whose on_stop yields before it
    // records itself
    let system = ProcessSystem::new().await;
    let order: OrderLog = Arc::new(Mutex::new(Vec::new()));
    let parent_order = order.clone();
    let parent = system
        .spawn(Props::new(move || YieldingParent {
            order: parent_order.clone(),
        }))
        .await;
    // A child spawned once the shutdown has begun is refused, so the parent's
    // on_start must have spawned it first.
    wait_until("the parent to finish on_start", || {
        parent.state() == ProcessState::Running
    })
    .await;

    // When: the system is shut down
    within("shutdown", system.shutdown()).await;

    // Then: the parent's on_stop finished before the child's ran. A Stop sent
    // to the child by shutdown would have let the child run while the parent
    // yielded.
    assert_eq!(
        *order.lock().expect(ORDER_LOCK),
        vec!["parent", "child"],
        "shutdown sends Stop only to top-level processes; a child is stopped \
         by its parent after the parent's on_stop"
    );
}

// (b) The timeout

#[tokio::test]
async fn shutdown_with_timeout_reports_the_process_still_registered_and_shutdown_resumes() {
    // Given: a process whose on_stop waits for a release
    let system = ProcessSystem::new().await;
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let lingering = system
        .spawn(lingering_props(entered.clone(), release.clone()))
        .await;

    // When: shutdown_with_timeout runs out
    let timed_out: ShutdownTimeout = within(
        "shutdown_with_timeout to give up",
        system.shutdown_with_timeout(Duration::from_millis(100)),
    )
    .await
    .expect_err("a process still in on_stop keeps the shutdown from finishing");

    // Then: it reports that pid alone, without the dead-letter processes
    assert_eq!(
        timed_out.remaining,
        vec![lingering.pid()],
        "remaining names every registered process but the dead-letter ones"
    );

    // And: nothing was forced; the process is still registered and in on_stop
    within("the lingering on_stop to begin", entered.notified()).await;
    assert!(
        system.lookup(lingering.pid()).await.is_some(),
        "a timeout does not remove the process"
    );
    assert_eq!(system.state(), SystemState::ShuttingDown);

    // When: the process is released and shutdown is called again
    release.notify_one();
    within("the resumed shutdown", system.shutdown()).await;

    // Then: everything has left
    assert!(system.lookup(lingering.pid()).await.is_none());
    assert_eq!(system.state(), SystemState::Stopped);
}

// (c) Dead letters from on_stop

#[tokio::test]
async fn a_dead_letter_sent_from_on_stop_is_handled_before_shutdown_returns() {
    // Given: a capture on this thread, two stopped processes, and a top-level
    // process whose on_stop tells them
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let filled = system.spawn(Props::new(|| Ghost)).await;
    let last = system.spawn(Props::new(|| Ghost)).await;
    for ghost in [&filled, &last] {
        ghost.stop().await.expect("a running process accepts Stop");
    }
    wait_until("both ghosts to stop", || {
        filled.state() == ProcessState::Stopped && last.state() == ProcessState::Stopped
    })
    .await;
    let last_pid = last.pid();
    {
        let filled = filled.clone();
        let last = last.clone();
        system
            .spawn(Props::new(move || Mourner {
                filled: filled.clone(),
                last: last.clone(),
            }))
            .await;
    }

    // When: the system is shut down
    within("shutdown", system.shutdown()).await;

    // Then: the dead-letter process has already logged the last words. This
    // reads the capture once, without waiting: the dead-letter process must
    // have handled its mailbox before it was stopped.
    assert!(
        dead_letter_logged(&capture, last_pid),
        "a dead letter sent from on_stop during shutdown must reach the \
         dead-letter process before it is stopped"
    );
}

/// Whether `capture` holds the dead-letter process's warning for `destination`.
fn dead_letter_logged(capture: &Capture, destination: Pid) -> bool {
    capture.events().into_iter().any(|event| {
        event.level == Level::WARN
            && event
                .fields
                .get("message")
                .is_some_and(|message| message.contains("dead letter: message undeliverable"))
            && event.fields.get("destination").map(String::as_str)
                == Some(destination.to_string().as_str())
    })
}

#[tokio::test]
async fn a_dead_letter_still_queued_when_shutdown_begins_is_handled_before_shutdown_returns() {
    // Given: a capture on this thread and a stopped process
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let ghost = system.spawn(Props::new(|| Ghost)).await;
    ghost.stop().await.expect("a running process accepts Stop");
    wait_until("the ghost to stop", || {
        ghost.state() == ProcessState::Stopped
    })
    .await;

    // When: a dead letter is sent, and the shutdown begins in the same poll of
    // this task, so the dead-letter process has not run since and the letter
    // is still in its mailbox when the shutdown reaches it
    assert!(
        ghost.tell(LastWords).await.is_err(),
        "a stopped process refuses the message, which becomes a dead letter"
    );
    within("shutdown", system.shutdown()).await;

    // Then: the dead-letter process handled its mailbox before it was stopped
    assert!(
        dead_letter_logged(&capture, ghost.pid()),
        "a dead letter queued before the dead-letter process is stopped must \
         be handled, not dropped with its mailbox"
    );
}

// The temporary process of ask_with_timeout

#[tokio::test]
async fn an_ask_in_flight_when_shutdown_begins_still_gets_its_reply() {
    // Given: a process holding an ask_with_timeout in its handler
    let system = ProcessSystem::new().await;
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let holder = {
        let entered = entered.clone();
        let release = release.clone();
        system
            .spawn(Props::new(move || Holder {
                entered: entered.clone(),
                release: release.clone(),
            }))
            .await
    };
    let asking = {
        let holder = holder.clone();
        tokio::spawn(async move { holder.ask_with_timeout(Hold, LIMIT).await })
    };
    within("the handler to take the ask", entered.notified()).await;

    // When: shutdown begins, and has had the chance to send its Stops
    let shutting_down = {
        let system = system.clone();
        tokio::spawn(async move { system.shutdown().await })
    };
    wait_until("the shutdown to begin", || {
        system.state() == SystemState::ShuttingDown
    })
    .await;
    let_ready_tasks_run().await;
    release.notify_one();

    // Then: the asker gets the handler's reply. A Stop sent to the temporary
    // process would have answered it with a timeout instead.
    let reply = within("the ask", asking)
        .await
        .expect("the asking task does not panic");
    match reply {
        Ok(value) => assert_eq!(value, HELD_REPLY),
        Err(AskError::Timeout { .. }) => {
            panic!("shutdown must not send Stop to the temporary process of an ask")
        }
        Err(other) => panic!("the ask must get the handler's reply, got {other:?}"),
    }

    // And: the shutdown finishes once the temporary process has left
    within("shutdown", shutting_down)
        .await
        .expect("the shutdown task does not panic");
    assert_eq!(system.state(), SystemState::Stopped);
}

// (d) Refused spawns

#[tokio::test]
async fn a_spawn_after_shutdown_returns_a_process_that_never_started() {
    // Given: a system that has shut down
    let system = ProcessSystem::new().await;
    within("shutdown", system.shutdown()).await;

    // When: a process is spawned
    let (props, started, _) = tracked_props();
    let refused = system.spawn(props).await;

    // Then: the proxy reads Stopped from the start, and nothing is registered
    assert_eq!(refused.state(), ProcessState::Stopped);
    assert!(system.lookup(refused.pid()).await.is_none());

    // And: it never started
    let_ready_tasks_run().await;
    assert!(
        !started.load(Ordering::SeqCst),
        "a refused spawn must not run on_start"
    );

    // And: it refuses whatever is sent to it
    assert!(refused.tell(Increment).await.is_err(), "tell is refused");
    match refused.ask(Increment).await {
        Err(AskError::DeadLetter { destination }) => assert_eq!(destination, refused.pid()),
        other => panic!("ask must be a dead letter, got {other:?}"),
    }
    assert!(refused.stop().await.is_err(), "stop is refused");
}

#[tokio::test]
async fn spawn_resident_after_shutdown_returns_a_stopped_process_for_a_type_never_started() {
    // Given: a system that has shut down before its resident was asked for
    let system = ProcessSystem::new().await;
    within("shutdown", system.shutdown()).await;

    // When: the resident is asked for, twice
    let refused = within(
        "spawn_resident",
        system.spawn_resident::<NeverStartedResident>(),
    )
    .await;
    let again = within(
        "spawn_resident",
        system.spawn_resident::<NeverStartedResident>(),
    )
    .await;

    // Then: it reads Stopped, is not registered, and never started
    assert_eq!(refused.state(), ProcessState::Stopped);
    assert!(system.lookup(refused.pid()).await.is_none());
    let_ready_tasks_run().await;
    assert!(
        !NEVER_STARTED_RESIDENT_STARTED.load(Ordering::SeqCst),
        "a refused resident must not run on_start"
    );
    assert!(refused.tell(Increment).await.is_err(), "tell is refused");

    // And: the table holds that stopped process, so the second ask resolves it
    assert_eq!(again.pid(), refused.pid());
}

#[tokio::test]
async fn spawn_resident_after_shutdown_returns_the_stopped_process_for_a_type_started_before() {
    // Given: a resident started before the shutdown
    let system = ProcessSystem::new().await;
    let before = system.spawn_resident::<EarlyResident>().await;

    // When: the system shuts down, and the resident is asked for again
    within("shutdown", system.shutdown()).await;
    let after = within("spawn_resident", system.spawn_resident::<EarlyResident>()).await;

    // Then: it is the same process, now stopped
    assert_eq!(after.pid(), before.pid());
    assert_eq!(after.state(), ProcessState::Stopped);
    assert!(system.lookup(after.pid()).await.is_none());
}

#[tokio::test]
async fn a_spawn_from_on_stop_during_shutdown_is_refused_and_does_not_hold_up_the_parent() {
    // Given: a top-level process whose on_stop spawns through a clone of the
    // system and through its own context
    let system = ProcessSystem::new().await;
    let via_system: RefusedSlot = Arc::new(Mutex::new(None));
    let via_child: RefusedSlot = Arc::new(Mutex::new(None));
    let via_system_started = Arc::new(AtomicBool::new(false));
    let via_child_started = Arc::new(AtomicBool::new(false));
    let spawner = {
        let system_clone = system.clone();
        let via_system = via_system.clone();
        let via_child = via_child.clone();
        let via_system_started = via_system_started.clone();
        let via_child_started = via_child_started.clone();
        system
            .spawn(Props::new(move || LateSpawner {
                system: system_clone.clone(),
                via_system: via_system.clone(),
                via_system_started: via_system_started.clone(),
                via_child: via_child.clone(),
                via_child_started: via_child_started.clone(),
            }))
            .await
    };

    // When: the system is shut down
    within("shutdown", system.shutdown()).await;

    // Then: the spawn through the system was refused
    let top = via_system
        .lock()
        .expect(SLOT_LOCK)
        .expect("on_stop spawned through the system");
    assert_eq!(top.state, ProcessState::Stopped);
    assert!(system.lookup(top.pid).await.is_none());
    assert!(!via_system_started.load(Ordering::SeqCst));

    // And: the spawn of a child was refused too
    let child = via_child
        .lock()
        .expect(SLOT_LOCK)
        .expect("on_stop spawned a child");
    assert_eq!(child.state, ProcessState::Stopped);
    assert!(system.lookup(child.pid).await.is_none());
    assert!(!via_child_started.load(Ordering::SeqCst));

    // And: the refused child did not keep its parent from leaving
    assert!(system.lookup(spawner.pid()).await.is_none());
    assert_eq!(system.state(), SystemState::Stopped);
}

#[tokio::test]
async fn a_stream_props_after_shutdown_is_ok_with_a_stopped_process() {
    // Given: a system that has shut down
    let system = ProcessSystem::new().await;
    within("shutdown", system.shutdown()).await;

    // When: a stream is spawned
    let stream = system
        .spawn(StreamProps::<u32>::new(ProcessName::new(
            "shutdown-refused-topic",
        )))
        .await
        .expect("a refused stream spawn is Ok, not a SpawnError");

    // Then: the stream never started
    assert_eq!(stream.state(), ProcessState::Stopped);
    assert!(system.lookup(stream.pid()).await.is_none());
}

// (e) The system state

#[tokio::test]
async fn the_system_state_moves_from_running_through_shutting_down_to_stopped() {
    // Given: a running system with a process that reads the state in on_stop
    let system = ProcessSystem::new().await;
    assert_eq!(system.state(), SystemState::Running);
    let seen = Arc::new(Mutex::new(None));
    {
        let system_clone = system.clone();
        let seen = seen.clone();
        system
            .spawn(Props::new(move || StateReader {
                system: system_clone.clone(),
                seen: seen.clone(),
            }))
            .await;
    }
    assert_eq!(
        system.state(),
        SystemState::Running,
        "spawning does not change the state"
    );

    // When: the system is shut down
    within("shutdown", system.shutdown()).await;

    // Then: the process saw ShuttingDown, and the system is now Stopped
    assert_eq!(
        *seen.lock().expect(SLOT_LOCK),
        Some(SystemState::ShuttingDown)
    );
    assert_eq!(system.state(), SystemState::Stopped);
}

// (f) Idempotence

#[tokio::test]
async fn two_clones_shutting_down_at_once_both_return() {
    // Given: a process whose on_stop waits for a release
    let system = ProcessSystem::new().await;
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    system
        .spawn(lingering_props(entered.clone(), release.clone()))
        .await;

    // When: two clones shut down while that process is still in on_stop
    let first = {
        let system = system.clone();
        tokio::spawn(async move { system.shutdown().await })
    };
    let second = {
        let system = system.clone();
        tokio::spawn(async move { system.shutdown().await })
    };
    within("the lingering on_stop to begin", entered.notified()).await;
    let_ready_tasks_run().await;
    release.notify_one();

    // Then: both return, and the system has stopped
    within("the first shutdown", first)
        .await
        .expect("the first shutdown task does not panic");
    within("the second shutdown", second)
        .await
        .expect("the second shutdown task does not panic");
    assert_eq!(system.state(), SystemState::Stopped);
}

#[tokio::test]
async fn a_shutdown_after_a_finished_shutdown_returns() {
    // Given: a system that has shut down
    let system = ProcessSystem::new().await;
    let (props, _, _) = tracked_props();
    system.spawn(props).await;
    within("the first shutdown", system.shutdown()).await;

    // When / Then: shutting down again returns, and the system stays Stopped
    within("the second shutdown", system.shutdown()).await;
    within(
        "shutdown_with_timeout",
        system.shutdown_with_timeout(Duration::from_millis(100)),
    )
    .await
    .expect("nothing is left to wait for");
    assert_eq!(system.state(), SystemState::Stopped);
}

// (g) Nothing spawned

#[tokio::test]
async fn a_system_with_nothing_spawned_shuts_down() {
    // Given: a system with only its dead-letter processes
    let system = ProcessSystem::new().await;

    // When: it is shut down
    within("shutdown", system.shutdown()).await;

    // Then: it has stopped, the dead-letter processes included
    assert_eq!(system.state(), SystemState::Stopped);
}
