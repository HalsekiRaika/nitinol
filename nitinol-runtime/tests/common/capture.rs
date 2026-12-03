//! A `tracing::Subscriber` that records every event, with the `process` span
//! it was emitted in.
//!
//! Install it with `tracing::subscriber::set_default`, so it sees only the
//! installing thread. A test that uses it runs on a current-thread runtime,
//! where every process task is polled on the test's thread, and no other test
//! in the binary is affected.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Debug;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

/// How long any one wait here may take before the test fails.
const LIMIT: Duration = Duration::from_secs(5);

const CAPTURE_LOCK: &str = "the capture guards only pushes and reads, so no holder panics";

/// The field a test event carries so the test can find it among the others.
const MARKER: &str = "marker";

const PROCESS_SPAN: &str = "process";

pub(crate) type Fields = BTreeMap<String, String>;

#[derive(Default)]
struct FieldMap(Fields);

impl Visit for FieldMap {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

#[derive(Clone)]
struct SpanData {
    name: &'static str,
    parent: Option<u64>,
    fields: Fields,
}

/// One captured event, with the nearest enclosing `process` span, if any.
#[derive(Clone, Debug)]
pub(crate) struct CapturedEvent {
    pub(crate) level: Level,
    pub(crate) fields: Fields,
    pub(crate) process_span: Option<Fields>,
}

#[derive(Default)]
struct State {
    spans: HashMap<u64, SpanData>,
    /// The spans entered on this thread, innermost last.
    stack: Vec<u64>,
    events: Vec<CapturedEvent>,
}

impl State {
    fn process_span_of(&self, mut current: Option<u64>) -> Option<Fields> {
        while let Some(id) = current {
            let span = self.spans.get(&id)?;
            if span.name == PROCESS_SPAN {
                return Some(span.fields.clone());
            }
            current = span.parent;
        }
        None
    }
}

#[derive(Clone, Default)]
pub(crate) struct Capture {
    next_id: Arc<AtomicU64>,
    state: Arc<Mutex<State>>,
}

impl Capture {
    pub(crate) fn events(&self) -> Vec<CapturedEvent> {
        self.state.lock().expect(CAPTURE_LOCK).events.clone()
    }

    pub(crate) async fn wait_for(
        &self,
        what: &str,
        find: impl Fn(&CapturedEvent) -> bool,
    ) -> CapturedEvent {
        let deadline = Instant::now() + LIMIT;
        loop {
            if let Some(event) = self.events().into_iter().find(&find) {
                return event;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub(crate) async fn marked(&self, marker: &str) -> CapturedEvent {
        self.wait_for(&format!("the event marked {marker}"), |event| {
            event.fields.get(MARKER).map(String::as_str) == Some(marker)
        })
        .await
    }
}

impl Subscriber for Capture {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn register_callsite(
        &self,
        _metadata: &'static Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        // Other threads of this binary run without this subscriber, so the
        // decision has to be made at each call, not cached for the callsite.
        tracing::subscriber::Interest::sometimes()
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let mut fields = FieldMap::default();
        span.record(&mut fields);
        let mut state = self.state.lock().expect(CAPTURE_LOCK);
        let parent = match span.parent() {
            Some(parent) => Some(parent.into_u64()),
            None if span.is_contextual() => state.stack.last().copied(),
            None => None,
        };
        state.spans.insert(
            id,
            SpanData {
                name: span.metadata().name(),
                parent,
                fields: fields.0,
            },
        );
        Id::from_u64(id)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        let mut fields = FieldMap::default();
        values.record(&mut fields);
        let mut state = self.state.lock().expect(CAPTURE_LOCK);
        if let Some(data) = state.spans.get_mut(&span.into_u64()) {
            data.fields.extend(fields.0);
        }
    }

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = FieldMap::default();
        event.record(&mut fields);
        let mut state = self.state.lock().expect(CAPTURE_LOCK);
        let parent = match event.parent() {
            Some(parent) => Some(parent.into_u64()),
            None if event.is_contextual() => state.stack.last().copied(),
            None => None,
        };
        let process_span = state.process_span_of(parent);
        state.events.push(CapturedEvent {
            level: *event.metadata().level(),
            fields: fields.0,
            process_span,
        });
    }

    fn enter(&self, span: &Id) {
        self.state
            .lock()
            .expect(CAPTURE_LOCK)
            .stack
            .push(span.into_u64());
    }

    fn exit(&self, span: &Id) {
        let mut state = self.state.lock().expect(CAPTURE_LOCK);
        if let Some(position) = state.stack.iter().rposition(|id| *id == span.into_u64()) {
            state.stack.remove(position);
        }
    }
}
