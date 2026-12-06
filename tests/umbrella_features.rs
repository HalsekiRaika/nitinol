// Feature: runtime

/// When the "runtime" feature is enabled, nitinol::runtime re-exports must be
/// accessible and the ProcessSystem must be constructible.
#[cfg(feature = "runtime")]
#[tokio::test]
async fn runtime_feature_exposes_process_system() {
    // Given: import via the umbrella crate under the "runtime" feature
    // (import statement is in the test body to avoid compile errors without the feature)
    use nitinol::runtime::ProcessSystem;

    // When: create a ProcessSystem via the umbrella re-export
    let _system = ProcessSystem::new().await;

    // Then: no panic, system is usable
}

// Feature: persistence

/// When the "persistence" feature is enabled, nitinol::persistence types must
/// be accessible.
///
/// The stream key an aggregate is persisted under is the identifier this layer
/// owns. A projection's identifier is not: it names a consumer
/// `nitinol-eventsource` owns, and it is reached through that facade — see
/// `eventsource_feature_exposes_the_projection_identifier`.
#[cfg(feature = "persistence")]
#[test]
fn persistence_feature_exposes_id_types() {
    use nitinol::persistence::AggregateId;

    let _agg = AggregateId::new("test");
}

// Feature: eventsource

/// When the "eventsource" feature is enabled, nitinol::eventsource types must
/// be accessible, including the aggregate and projection APIs.
#[cfg(feature = "eventsource")]
#[test]
fn eventsource_feature_exposes_aggregate_and_projection() {
    // These types come from nitinol::eventsource re-export
    use nitinol::contract::{Codec, Format, MediaType};
    use nitinol::eventsource::{Aggregate, AggregateProps, Event, Never, ProjectorProps};
    // EventType is defined in nitinol-contract and re-exported by
    // nitinol-persistence; the eventsource feature transitively enables the
    // persistence feature, so nitinol::persistence names it too.
    use nitinol::persistence::{EventType, Family, TypeName};

    // Minimal dummy types satisfying the trait bounds required by AggregateProps<A: Aggregate>.
    #[derive(Clone)]
    struct DummyEvent;

    struct DummyCodec;
    impl Format for DummyCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/octet-stream");
    }

    impl Codec<DummyEvent> for DummyCodec {
        type Error = std::convert::Infallible;

        fn encode(_event: &DummyEvent) -> Result<bytes::Bytes, Self::Error> {
            Ok(bytes::Bytes::new())
        }

        fn decode(_payload: &[u8]) -> Result<DummyEvent, Self::Error> {
            Ok(DummyEvent)
        }
    }

    impl Event for DummyEvent {
        const EVENT_TYPE: EventType = EventType::new(Family::new("dummy"), TypeName::new("event"));

        type Codec = DummyCodec;
    }

    #[derive(Default)]
    struct DummyAggregate;
    impl Aggregate for DummyAggregate {
        type Event = DummyEvent;
        type Recover = Never;
        fn apply(&mut self, _event: DummyEvent) {}
    }

    // Compile-time check: the types are in scope and bounds are satisfied.
    let _ = std::marker::PhantomData::<AggregateProps<DummyAggregate>>;
    let _ = std::marker::PhantomData::<ProjectorProps<(), ()>>;
}

/// When the "eventsource" feature is enabled, a projection's identifier must be
/// reachable through the umbrella — from the facade root and from the
/// `projection` module both.
///
/// The facade is an explicit re-export list rather than a glob, so the move
/// from `nitinol-persistence` to `nitinol-eventsource` has to be followed here:
/// an umbrella user whose `nitinol::persistence::ProjectionId` stopped
/// resolving and who had nothing to reach instead could not name a projection
/// at all.
#[cfg(feature = "eventsource")]
#[test]
fn eventsource_feature_exposes_the_projection_identifier() {
    use nitinol::eventsource::ProjectionId;

    let through_the_root = ProjectionId::new("test");
    let through_the_module: nitinol::eventsource::projection::ProjectionId =
        through_the_root.clone();

    assert_eq!(
        through_the_module.as_str(),
        through_the_root.as_str(),
        "the facade root and the projection module must name one type"
    );
}

// Feature: eventsource — SystemEvent system must NOT be exposed at umbrella root

/// Regression guard: the umbrella facade (`pub mod eventsource`) must expose all
/// user-facing root items and sub-modules, while deliberately NOT including the
/// framework-internal items — `SystemEvent`, `SystemEventDecodeError`,
/// `DeclaresEventType`, `MatchesEventType` and `EventAppending` (excluded from
/// the umbrella re-export).
///
/// The test body is a compile-time check only: it passes if every import
/// resolves successfully.  No runtime assertions are needed because the
/// absence of the framework-internal items is enforced structurally by the
/// facade's explicit re-export list.
#[cfg(feature = "eventsource")]
#[test]
fn eventsource_facade_exposes_user_api_without_system_event() {
    // Root-level re-exports
    #[allow(unused_imports)]
    use nitinol::eventsource::{
        // decision
        Accepting,
        // core traits
        Aggregate,
        // process builder
        AggregateProps,
        AggregateProxy,
        AggregateTellTarget,
        // errors
        AskError,
        // durable stream
        CursorSet,
        CursorUnset,
        Decider,
        Decision,
        DurableStream,
        DurableStreamProxy,
        DurableSubscription,
        Event,
        // projection
        EventEnvelope,
        EventSet,
        EventUnset,
        ExecError,
        MissingSnapshotSlot,
        OriginSet,
        OriginUnset,
        ProjectionContext,
        Projector,
        ProjectorProps,
        // query
        Query,
        SequenceCursor,
        // snapshot
        SnapshotPersistor,
        SnapshotPersistorProxy,
        SnapshotSaveError,
        Snapshotable,
        TellError,
        TxProvider,
    };
    // Sub-modules must be accessible.
    #[allow(unused_imports)]
    use nitinol::eventsource::{codec, error, projection, system};
    // The test passes if the above imports all compile.
}

/// The contingent system and the bound its entry points carry are reached
/// through the facade, on the path `nitinol-eventsource` gives them.
///
/// A saga's dispatch mapping names both, so a user writing one against the
/// umbrella has to be able to name them there. Compile-time only, like the
/// facade check above.
#[cfg(feature = "eventsource")]
#[test]
fn eventsource_facade_exposes_the_contingent_system() {
    #[allow(unused_imports)]
    use nitinol::eventsource::system::ContingentSystem;
    #[allow(unused_imports)]
    use nitinol::eventsource::RecoverOnContingent;
}

/// The policy `AggregateProxy::ask_with_retry` takes is reached through the
/// facade beside the proxy, so a caller writing against the umbrella can build
/// one. Compile-time only, like the facade checks above.
#[cfg(feature = "eventsource")]
#[test]
fn eventsource_facade_exposes_the_retry_policy() {
    #[allow(unused_imports)]
    use nitinol::eventsource::RetryPolicy;
}

// Feature: eventsource — error facade exposes only user-facing types

/// Regression guard: `nitinol::eventsource::error` must expose exactly the
/// user-facing error types and nothing else.
///
/// `SystemEventDecodeError` (framework-internal) must NOT be importable via
/// `nitinol::eventsource::error`. The negative check is enforced structurally
/// by the explicit re-export list in `src/lib.rs` and by the `trybuild`
/// compile-fail test in `tests/eventsource_facade_visibility.rs`.
///
/// This test covers the positive side: every user-facing type must be
/// accessible through the `error` facade.
#[cfg(feature = "eventsource")]
#[test]
fn eventsource_error_facade_exposes_user_facing_types() {
    #[allow(unused_imports)]
    use nitinol::eventsource::error::{
        AskError, CodecError, ExecError, MissingSnapshotSlot, PersistError, SnapshotSaveError,
        TellError,
    };

    // CodecError, PersistError and SnapshotSaveError are concrete enums, and
    // MissingSnapshotSlot a concrete struct; verify they are in scope.
    let _ = std::marker::PhantomData::<CodecError>;
    let _ = std::marker::PhantomData::<MissingSnapshotSlot>;
    let _ = std::marker::PhantomData::<PersistError>;
    let _ = std::marker::PhantomData::<SnapshotSaveError>;
    // AskError<R>, ExecError<E> have type parameters — use Infallible as a stand-in.
    let _ = std::marker::PhantomData::<AskError<std::convert::Infallible>>;
    let _ = std::marker::PhantomData::<ExecError<std::convert::Infallible>>;
    let _ = std::marker::PhantomData::<TellError>;
    // If `SystemEventDecodeError` were in the facade the compile-fail test in
    // tests/eventsource_facade_visibility.rs would catch it.
}

// Feature: postgres

/// When the "postgres" feature is enabled, the sqlx provider must be reachable
/// through the umbrella crate, and its store must be usable as the framework's
/// `Journal` handle.
///
/// Without the feature the provider is not part of the build at all, which is
/// what `optional = true` on the dependency gives: there is nothing to import
/// and this test is not compiled.
#[cfg(feature = "postgres")]
#[test]
fn postgres_feature_exposes_the_sqlx_event_store() {
    use nitinol::persistence::store::Journal;
    use nitinol::persistence::{linked_registry, DeclarationKind, EventRegistryError};
    use nitinol::sqlx::sqlx::PgPool;
    use nitinol::sqlx::PostgresEventStore;

    // Compile-time check: what the provider builds is what the framework plugs in.
    fn plugged_in(store: PostgresEventStore) -> Journal {
        Journal::from(store)
    }
    let _: fn(PostgresEventStore) -> Journal = plugged_in;

    // A store is opened over a pool alone: the declarations it checks for
    // collisions are the ones its binary linked, so there is no registry for a
    // caller to pass in — and none for a caller to forget to pass in.
    let _: fn(PgPool) -> Result<PostgresEventStore, EventRegistryError> = PostgresEventStore::new;

    let registry = linked_registry()
        .expect("a build whose linked event types claim distinct canonical paths builds one");
    assert!(
        registry
            .lookup(
                DeclarationKind::Event,
                &"dummy.event"
                    .parse()
                    .expect("a fixture path parses as a materialized path"),
            )
            .is_none(),
        "collection lists the declarations the build linked, and nothing declares this one"
    );
}
