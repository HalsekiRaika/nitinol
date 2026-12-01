//! An index partition that panics is not rebuilt.
//!
//! ```gherkin
//!   Scenario: an index partition that panics
//!     Given several sagas with pending deadlines
//!     When the index rebuilds from the schedule facts, and a later schedule
//!          load of its partition panics
//!     Then the partition ends, and no second incarnation rebuilds the index
//! ```
//!
//! A panic in a reader is a bug, and the partition it ended is not rebuilt in
//! place to read on as if it had not happened. The panic here is the journal's,
//! on the index's second schedule load — after the first incarnation has
//! rebuilt, and long before any deadline is due.
//!
//! Each incarnation reports its rebuild once, with the number of deadlines it
//! restored, so a single report is a single incarnation; a schedule load after
//! the one that panicked could only have come from a partition put back in its
//! place.

#[path = "common/helpers.rs"]
mod common;
#[path = "common/deadline_index.rs"]
mod deadline_index;
use deadline_index::{
    field, fired, is_schedule_load, now_millis, probe_system, seed_scheduled, spawn_index_saga,
    wait_until_queries, Capture, ProbeJournal, COUNT, REBUILT, REMINDER, TEST_POLL_INTERVAL,
};

use std::time::Duration;

use nitinol_persistence::store::InMemoryEventStore;
use nitinol_saga::{SagaId, Subscription};

const SAGAS: [&str; 3] = [
    "deadline-index-rebuild-1",
    "deadline-index-rebuild-2",
    "deadline-index-rebuild-3",
];

/// Far enough out that the panic below has happened before any is due.
const AFTER: Duration = Duration::from_millis(1_500);

/// The index's schedule load that panics: the first incarnation's second tick.
const FAILING_SCHEDULE_LOAD: usize = 2;

#[tokio::test]
async fn an_index_partition_that_panics_is_not_rebuilt() {
    // Given
    let capture = Capture::installed();
    let probe = ProbeJournal::panicking_on_schedule_load(
        InMemoryEventStore::default(),
        FAILING_SCHEDULE_LOAD,
    );
    let journal = probe.journal();
    let scheduled_at = now_millis();
    for saga in SAGAS {
        seed_scheduled(
            &journal,
            &SagaId::new(saga),
            1,
            REMINDER,
            AFTER,
            saga,
            scheduled_at,
        )
        .await;
    }
    let system = probe_system(&probe).await;

    // When: the index starts, rebuilds, and a later schedule load panics.
    let fired = fired();
    let _host = spawn_index_saga(
        &system,
        Subscription::stream("deadline-index-rebuild-unused-upstream"),
        1,
        &fired,
    )
    .await;
    wait_until_queries(
        &probe,
        is_schedule_load,
        FAILING_SCHEDULE_LOAD,
        "the index must load the schedule facts up to the load that panics",
    )
    .await;

    // Then: no partition loads the schedule facts in its place.
    tokio::time::sleep(TEST_POLL_INTERVAL * 8).await;
    let schedule_loads = probe.queries().into_iter().filter(is_schedule_load).count();
    assert_eq!(
        schedule_loads, FAILING_SCHEDULE_LOAD,
        "an index partition whose schedule load panicked must not be rebuilt to load \
         them again"
    );

    // And: the index was rebuilt once, by the one incarnation.
    let rebuilt = capture.rebuilt();
    let counts: Vec<Option<&str>> = rebuilt.iter().map(|fields| field(fields, COUNT)).collect();
    let expected = SAGAS.len().to_string();
    assert_eq!(
        counts,
        vec![Some(expected.as_str())],
        "the first incarnation must report `{REBUILT}` once with all {expected} pending \
         deadlines, and no second incarnation may report another; the capture held \
         {rebuilt:?}"
    );
}
