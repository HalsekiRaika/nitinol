//! Integration tests for the `process` tracing span every process runs under.
//!
//! These tests pin down:
//! - a tracing event emitted inside a handler belongs to a `process` span whose
//!   `pid` is the pid of the process that emitted it
//! - the span carries the process's `name` when it has one, and records no
//!   `name` when it has none
//! - a handler panic is logged as an `ERROR` event in that span, carrying the
//!   panic's text, whether the payload is a `&'static str` or a `String`
//! - a `Failure` declared with `ctx.fail` is logged in that span, carrying its
//!   source's text: as `ERROR` for `Corrupt`, as `WARN` for `Unavailable`
//!
//! What is not pinned: the event's message, the name of the field that holds
//! the panic's or the source's text, and the target.
//!
//! The capture is `crate::capture::Capture`, installed with `set_default`, so
//! it sees only this thread. Each test runs on a current-thread runtime, where
//! every process task is polled on the test's thread, and no other test in the
//! binary is affected.

use std::time::{Duration, Instant};

use tracing::Level;

use nitinol_runtime::ident::ProcessName;
use nitinol_runtime::process::{Process, ProcessContext, Receive};
use nitinol_runtime::{Failure, IdleTimeout, ProcessSystem, Props, SupervisionStrategy};

use crate::capture::{Capture, CapturedEvent};

/// How long any one wait here may take before the test fails.
const LIMIT: Duration = Duration::from_secs(5);

// A process that emits a marked event, or panics, when told to

/// Emits an `INFO` event carrying `marker`.
struct Emit(&'static str);

/// Panics with a `&'static str` payload.
struct PanicWithStr;

/// Panics with a `String` payload naming `text`.
struct PanicWithString(&'static str);

struct Emitter;

impl Process for Emitter {}

impl Receive<Emit> for Emitter {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        msg: Emit,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        tracing::info!(marker = msg.0, "emitted from a handler");
        Ok(())
    }
}

const STR_PANIC: &str = "the fixture handler panics with a str payload";

impl Receive<PanicWithStr> for Emitter {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        _: PanicWithStr,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        std::panic::panic_any(STR_PANIC);
    }
}

impl Receive<PanicWithString> for Emitter {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        msg: PanicWithString,
        _ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        panic!("the fixture handler panics with {}", msg.0);
    }
}

/// Declares `Failure::Unavailable` whose source reads the given text.
struct DeclareUnavailable(&'static str);

/// Declares `Failure::Corrupt` whose source reads the given text.
struct DeclareCorrupt(&'static str);

impl Receive<DeclareUnavailable> for Emitter {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        msg: DeclareUnavailable,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        ctx.fail(Failure::Unavailable {
            source: msg.0.into(),
            retry_after: None,
        });
        Ok(())
    }
}

impl Receive<DeclareCorrupt> for Emitter {
    type Response = ();
    type Error = std::convert::Infallible;
    async fn recv(
        &mut self,
        msg: DeclareCorrupt,
        ctx: &mut ProcessContext<Self>,
    ) -> Result<(), std::convert::Infallible> {
        ctx.fail(Failure::Corrupt {
            source: msg.0.into(),
        });
        Ok(())
    }
}

fn emitter_props() -> Props<Emitter> {
    Props::new(|| Emitter).with_idle_timeout(IdleTimeout::Persistent)
}

/// Waits for an `ERROR` event, in a `process` span, one of whose fields
/// contains `text`.
async fn panic_logged(capture: &Capture, text: &str) -> CapturedEvent {
    capture
        .wait_for("the panic to be logged", |event| {
            event.level == Level::ERROR
                && event.process_span.is_some()
                && event.fields.values().any(|value| value.contains(text))
        })
        .await
}

#[tokio::test]
async fn a_handler_event_belongs_to_the_process_span_of_its_pid() {
    // Given: a capture on this thread, and a running process
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(emitter_props()).await;

    // When: its handler emits an event
    proxy
        .ask(Emit("pid-of-the-emitter"))
        .await
        .expect("a running process answers");

    // Then: the event is inside a `process` span whose pid is that process's
    let event = capture.marked("pid-of-the-emitter").await;
    let span = event
        .process_span
        .expect("a handler event is inside a `process` span");
    assert_eq!(
        span.get("pid").map(String::as_str),
        Some(proxy.pid().to_string().as_str())
    );
}

#[tokio::test]
async fn the_process_span_records_a_name_only_for_a_named_process() {
    // Given: a capture on this thread, a named process and an unnamed one
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let named = system
        .spawn(emitter_props().with_name(ProcessName::new("span-test-emitter")))
        .await;
    let unnamed = system.spawn(emitter_props()).await;

    // When: each handler emits an event
    named
        .ask(Emit("from-the-named"))
        .await
        .expect("a running process answers");
    unnamed
        .ask(Emit("from-the-unnamed"))
        .await
        .expect("a running process answers");

    // Then: the named process's span carries its name
    let named_span = capture
        .marked("from-the-named")
        .await
        .process_span
        .expect("a handler event is inside a `process` span");
    assert_eq!(
        named_span.get("name").map(String::as_str),
        Some("span-test-emitter")
    );
    assert_eq!(
        named_span.get("pid").map(String::as_str),
        Some(named.pid().to_string().as_str())
    );

    // And: the unnamed process's span records no name at all
    let unnamed_span = capture
        .marked("from-the-unnamed")
        .await
        .process_span
        .expect("a handler event is inside a `process` span");
    assert_eq!(
        unnamed_span.get("name"),
        None,
        "an unnamed process records no name, got {unnamed_span:?}"
    );
    assert_eq!(
        unnamed_span.get("pid").map(String::as_str),
        Some(unnamed.pid().to_string().as_str())
    );
}

#[tokio::test]
async fn a_handler_panic_with_a_str_payload_is_logged_in_its_process_span() {
    // Given: a capture on this thread, and a running process
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(emitter_props()).await;

    // When: its handler panics with a `&'static str`
    proxy
        .tell(PanicWithStr)
        .await
        .expect("a running process accepts a tell");

    // Then: an ERROR event carrying the panic's text is logged in the
    // process's span
    let event = panic_logged(&capture, STR_PANIC).await;
    let span = event.process_span.expect("selected for being in a span");
    assert_eq!(
        span.get("pid").map(String::as_str),
        Some(proxy.pid().to_string().as_str())
    );
}

#[tokio::test]
async fn a_handler_panic_with_a_string_payload_is_logged_in_its_process_span() {
    // Given: a capture on this thread, and a running process
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(emitter_props()).await;

    // When: its handler panics with a formatted `String`
    proxy
        .tell(PanicWithString("a formatted payload"))
        .await
        .expect("a running process accepts a tell");

    // Then: an ERROR event carrying the panic's text is logged in the
    // process's span
    let event = panic_logged(
        &capture,
        "the fixture handler panics with a formatted payload",
    )
    .await;
    let span = event.process_span.expect("selected for being in a span");
    assert_eq!(
        span.get("pid").map(String::as_str),
        Some(proxy.pid().to_string().as_str())
    );
}

/// Every captured event one of whose fields contains `text`.
fn events_carrying(capture: &Capture, text: &str) -> Vec<CapturedEvent> {
    capture
        .events()
        .into_iter()
        .filter(|event| event.fields.values().any(|value| value.contains(text)))
        .collect()
}

const UNAVAILABLE_SOURCE: &str = "the fixture's upstream is unreachable";

const CORRUPT_SOURCE: &str = "the fixture's invariant is broken";

#[tokio::test]
async fn an_unavailable_failure_is_logged_as_warn_in_its_process_span() {
    // Given: a capture on this thread, and a running process under Resume
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let proxy = system
        .spawn(emitter_props().with_supervision_strategy(SupervisionStrategy::Resume))
        .await;

    // When: its handler declares `Unavailable`, and a later ask has returned
    proxy
        .tell(DeclareUnavailable(UNAVAILABLE_SOURCE))
        .await
        .expect("a running process accepts a tell");
    proxy
        .ask(Emit("after-the-unavailable"))
        .await
        .expect("Resume keeps the process running after Unavailable");

    // Then: the source's text is logged, only as WARN, in the process's span
    let events = events_carrying(&capture, UNAVAILABLE_SOURCE);
    assert!(
        !events.is_empty(),
        "an Unavailable failure must be logged with its source"
    );
    for event in &events {
        assert_eq!(
            event.level,
            Level::WARN,
            "an Unavailable failure is logged as WARN, got {event:?}"
        );
        let span = event
            .process_span
            .as_ref()
            .expect("the failure is logged inside a `process` span");
        assert_eq!(
            span.get("pid").map(String::as_str),
            Some(proxy.pid().to_string().as_str())
        );
    }
}

#[tokio::test]
async fn a_corrupt_failure_is_logged_as_error_in_its_process_span() {
    // Given: a capture on this thread, and a running process under Stop
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let system = ProcessSystem::new().await;
    let proxy = system.spawn(emitter_props()).await;
    let pid = proxy.pid();

    // When: its handler declares `Corrupt`, and the process has left the
    // registry
    proxy
        .tell(DeclareCorrupt(CORRUPT_SOURCE))
        .await
        .expect("a running process accepts a tell");
    let deadline = Instant::now() + LIMIT;
    while system.lookup(pid).await.is_some() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the failed process to leave the registry"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    // Then: the source's text is logged, only as ERROR, in the process's span
    let events = events_carrying(&capture, CORRUPT_SOURCE);
    assert!(
        !events.is_empty(),
        "a Corrupt failure must be logged with its source"
    );
    for event in &events {
        assert_eq!(
            event.level,
            Level::ERROR,
            "a Corrupt failure is logged as ERROR, got {event:?}"
        );
        let span = event
            .process_span
            .as_ref()
            .expect("the failure is logged inside a `process` span");
        assert_eq!(
            span.get("pid").map(String::as_str),
            Some(pid.to_string().as_str())
        );
    }
}
