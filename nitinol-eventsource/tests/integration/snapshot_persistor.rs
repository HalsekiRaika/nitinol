// Integration tests for the SnapshotPersistor process.
//
// SnapshotPersistor is a dedicated persistence process that owns Album.
// AggregateProcess communicates with it via SnapshotPersistorProxy, never holding
// the store directly — satisfying the Phase 2 lockless messaging design.
//
// A persistor is not started by hand: the system whose store holds a snapshot
// slot distributes the one process over it, and `system.snapshot_persistor()` is
// how every caller — an activation recovering from a snapshot, or a test — asks
// for it.

use bytes::Bytes;
use nitinol_eventsource::system::EventSourceSystem;
use nitinol_eventsource::SnapshotPersistorProxy;
use nitinol_persistence::provider::{CustomStore, PersistenceProvider};
use nitinol_persistence::store::{Album, InMemoryEventStore, InMemorySnapshotStore};
use nitinol_persistence::{AggregateId, PersistedSnapshot};
use nitinol_runtime::ProcessSystem;

// Test helpers

/// A system over an InMemorySnapshotStore, and the one persistor it distributes.
///
/// The system is handed back because it is what keeps that process reachable:
/// its node holds the cell the persistor was started in.
async fn setup() -> (
    EventSourceSystem<CustomStore<Album>>,
    SnapshotPersistorProxy,
) {
    let system = EventSourceSystem::builder(ProcessSystem::new().await)
        .with_persistence(PersistenceProvider::new(
            CustomStore::builder()
                .eventstore(InMemoryEventStore::default())
                .snapshot(InMemorySnapshotStore::default())
                .build(),
        ))
        .build()
        .await;
    let snapshot_ref = system.snapshot_persistor().await;
    (system, snapshot_ref)
}

fn make_snapshot(aggregate_id: &AggregateId, sequence: u64, value: u64) -> PersistedSnapshot {
    PersistedSnapshot {
        aggregate_id: aggregate_id.clone(),
        sequence,
        payload: Bytes::from(value.to_be_bytes().to_vec()),
        created_at: jiff::Timestamp::now(),
        snapshot_type: "fixture.Snapshot"
            .parse()
            .expect("a dotted path of identifiers is a materialized path"),
        content_type: "application/octet-stream".to_owned(),
        revision: 1,
    }
}

// SaveSnapshot + LoadLatestSnapshot: the ordinary path

/// After SaveSnapshot, LoadLatestSnapshot returns that same snapshot.
#[tokio::test]
async fn snapshot_persistor_save_and_load_latest() {
    // Given
    let (_system, snapshot_ref) = setup().await;
    let id = AggregateId::new("sp-save-load");
    let snapshot = make_snapshot(&id, 5, 42);

    // When
    snapshot_ref
        .save(snapshot)
        .await
        .expect("save must succeed");
    let loaded = snapshot_ref
        .load_latest(id)
        .await
        .expect("load_latest must succeed");

    // Then
    let loaded = loaded.expect("snapshot must be present after save");
    assert_eq!(
        loaded.sequence, 5,
        "loaded sequence must match saved sequence"
    );
    assert_eq!(
        loaded.payload,
        Bytes::from(42u64.to_be_bytes().to_vec()),
        "loaded payload must match saved payload"
    );
}

// LoadLatestSnapshot: None where no snapshot exists

/// For an aggregate_id no snapshot was saved for, LoadLatestSnapshot
/// returns None.
#[tokio::test]
async fn snapshot_persistor_load_when_no_snapshot_returns_none() {
    // Given
    let (_system, snapshot_ref) = setup().await;

    // When
    let loaded = snapshot_ref
        .load_latest(AggregateId::new("sp-no-snapshot"))
        .await
        .expect("load_latest must not error");

    // Then
    assert!(
        loaded.is_none(),
        "load_latest with no saved snapshot must return None"
    );
}

// LoadLatestSnapshot: the highest sequence after several saves

/// After saving sequence=3 and sequence=5, LoadLatestSnapshot returns
/// sequence=5.
#[tokio::test]
async fn snapshot_persistor_load_latest_returns_highest_sequence() {
    // Given: save two snapshots in ascending sequence order
    let (_system, snapshot_ref) = setup().await;
    let id = AggregateId::new("sp-latest");
    snapshot_ref
        .save(make_snapshot(&id, 3, 3))
        .await
        .expect("save seq=3 must succeed");
    snapshot_ref
        .save(make_snapshot(&id, 5, 5))
        .await
        .expect("save seq=5 must succeed");

    // When
    let loaded = snapshot_ref
        .load_latest(id)
        .await
        .expect("load_latest must succeed");

    // Then: the snapshot with the highest sequence is returned
    let loaded = loaded.expect("snapshot must be present");
    assert_eq!(
        loaded.sequence, 5,
        "load_latest must return the snapshot with highest sequence"
    );
    assert_eq!(
        loaded.payload,
        Bytes::from(5u64.to_be_bytes().to_vec()),
        "payload must correspond to sequence=5"
    );
}

// LoadLatestSnapshot: snapshots of different aggregate_ids do not mix

/// Snapshots saved under two aggregate_ids are independent of each other.
#[tokio::test]
async fn snapshot_persistor_load_isolates_by_aggregate_id() {
    // Given: save snapshots for id_a (value=10, seq=2) and id_b (value=20, seq=4)
    let (_system, snapshot_ref) = setup().await;
    let id_a = AggregateId::new("sp-isolate-a");
    let id_b = AggregateId::new("sp-isolate-b");

    snapshot_ref
        .save(make_snapshot(&id_a, 2, 10))
        .await
        .expect("save id_a must succeed");
    snapshot_ref
        .save(make_snapshot(&id_b, 4, 20))
        .await
        .expect("save id_b must succeed");

    // When
    let loaded_a = snapshot_ref
        .load_latest(id_a.clone())
        .await
        .expect("load_latest id_a must succeed");
    let loaded_b = snapshot_ref
        .load_latest(id_b.clone())
        .await
        .expect("load_latest id_b must succeed");

    // Then: each returns its own snapshot, unaffected by the other
    let snap_a = loaded_a.expect("id_a snapshot must be present");
    let snap_b = loaded_b.expect("id_b snapshot must be present");

    assert_eq!(
        snap_a.aggregate_id, id_a,
        "id_a snapshot must have correct aggregate_id"
    );
    assert_eq!(snap_a.sequence, 2, "id_a snapshot must have sequence=2");
    assert_eq!(
        snap_b.aggregate_id, id_b,
        "id_b snapshot must have correct aggregate_id"
    );
    assert_eq!(snap_b.sequence, 4, "id_b snapshot must have sequence=4");
}

// SaveSnapshot: load_latest returns the newest after an overwrite

/// Saving over the same aggregate_id with a higher sequence makes the next
/// LoadLatestSnapshot return the newer value.
#[tokio::test]
async fn snapshot_persistor_overwrite_returns_newer_snapshot() {
    // Given: save an initial snapshot, then overwrite with a newer one
    let (_system, snapshot_ref) = setup().await;
    let id = AggregateId::new("sp-overwrite");

    snapshot_ref
        .save(make_snapshot(&id, 1, 100))
        .await
        .expect("initial save must succeed");
    snapshot_ref
        .save(make_snapshot(&id, 10, 999))
        .await
        .expect("overwrite save must succeed");

    // When
    let loaded = snapshot_ref
        .load_latest(id)
        .await
        .expect("load_latest must succeed");

    // Then: the newer snapshot (seq=10) is returned
    let snap = loaded.expect("snapshot must be present");
    assert_eq!(
        snap.sequence, 10,
        "load_latest must return the newest snapshot"
    );
    assert_eq!(
        snap.payload,
        Bytes::from(999u64.to_be_bytes().to_vec()),
        "payload must correspond to the newest snapshot"
    );
}
