# Changelog

All notable changes to this workspace are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.12.0] - 2026-12-18

### Changed

- **BREAKING** (`nitinol-persistence`): depends on `jiff` 1 instead of 0.2.
  `AppendingEvent.occurred_at`, `AppendingEvent::of`,
  `LoadedEvent.occurred_at`, `TypedEvent.occurred_at` and
  `PersistedSnapshot.created_at` take and hold jiff 1's `Timestamp`, so a
  caller passing jiff 0.2's `Timestamp` no longer compiles.
- **BREAKING** (`nitinol-eventsource`): depends on `jiff` 1 instead of 0.2.
  The instants it hands over in a `LoadedEvent` (the transform given to
  `DurableStream`) and takes in a `PersistedSnapshot`
  (`SnapshotPersistorProxy::save`) are jiff 1's `Timestamp`, so a caller
  naming jiff 0.2's `Timestamp` there no longer compiles.
- **BREAKING** (`nitinol-saga`): depends on `jiff` 1 instead of 0.2.
  `PendingDeadline.due_at`, `SagaContext::with_now` and `SagaContext::now`
  take and return jiff 1's `Timestamp`, so a caller passing or reading jiff
  0.2's `Timestamp` there no longer compiles.
- **BREAKING** (`nitinol-sqlx`): depends on `jiff` 1 instead of 0.2. The
  `occurred_at` of an event row and the `created_at` of a snapshot the store
  writes and reads back are jiff 1's `Timestamp`, so a caller passing jiff
  0.2's `Timestamp` to the store no longer compiles.
- **BREAKING** (`nitinol-conformance`): depends on `jiff` 1 instead of 0.2.
  The rows the kit appends through the machine under test are stamped with
  jiff 1's `Timestamp`, so an event store written against jiff 0.2's
  `Timestamp` no longer compiles with the kit.
- **BREAKING** (`nitinol-store-conformance`): depends on `jiff` 1 instead of
  0.2. The events and snapshots the kit hands the store under test carry
  jiff 1's `Timestamp`, so a store written against jiff 0.2's `Timestamp` no
  longer compiles with the kit.

## [0.11.0] - 2026-12-15

### Added

- (`nitinol-contract`): `MediaType`, a content type such as
  `application/json`, built in `const` by `MediaType::new`, which refuses a
  value outside `type "/" subtype *( ";" parameter )` while the constant is
  evaluated. `as_str`, `Display`, `essence` (the value without its parameters)
  and `structured_suffix` (`json` for `application/vnd.shop.order+json`).
  Re-exported as `nitinol::contract::MediaType`, `nitinol_persistence::MediaType`
  and `nitinol_eventsource::codec::MediaType`.
- (`nitinol-contract`): `Format`, the trait a codec type names its content type
  through, as `const CONTENT_TYPE: MediaType`. Re-exported as
  `nitinol::contract::Format` and `nitinol_eventsource::codec::Format`.
- (`nitinol-contract`): `Event::REVISION: u32`, the revision of an event's wire
  shape, 1 unless the event states another.
- (`nitinol-contract`): `MaterializedPath::matches_type` and
  `MaterializedPath::matches`, which compare a path with a declared
  `EventType` segment by segment.
- (`nitinol-contract`): the `Snapshot` trait, declared on a snapshot value
  with `SNAPSHOT_TYPE`, `REVISION` (1 unless stated) and `Codec`.
  `nitinol-macros`: `#[derive(Snapshot)]` with
  `#[snapshot(family = "...", codec = ..., revision = N)]` (`revision`
  optional), which writes the impl, places an `EventRegistryEntry` of kind
  `Snapshot` in `EVENT_REGISTRY`, and exports the symbol
  `_nitinol_snapshot_<path>`. Trait and derive are reachable as
  `nitinol::contract::Snapshot` and `nitinol::eventsource::Snapshot`.
- (`nitinol-contract`): `DeclarationKind` (`Event` or `Snapshot`), the kind of
  declaration an `EventRegistryEntry` was built for.
- (`nitinol-macros`): `#[event(revision = N)]`, an integer literal of at least
  1, which `#[derive(Event)]` writes as `const REVISION: u32 = N` and carries
  into the entry it places. `revision = 0` and a non-integer are refused at the
  attribute.
- (`nitinol-persistence`, `nitinol-sqlx`): a row of an event type the binary
  does not declare is loaded as it is, with the path it carries, instead of
  failing its load. A typed read and a projector still leave it out.
- (`nitinol-persistence`): `linked_registry()`, the declarations this binary
  linked, and `EventRegistry::lookup(kind, &path)`, `declarations()`, `len()`
  and `is_empty()`. Reachable as `nitinol::persistence::linked_registry`.
- (`nitinol-sqlx`): `MalformedEventType { path, source }`, the backend cause
  of a row whose event type column is not a materialized path. Only that row's
  load fails; the rows around it are still served.
- (`nitinol-persistence`): `LoadError::ContentTypeMismatch { event_type,
  stream_key, global_sequence, stored, expected }` and
  `LoadError::UnsupportedRevision { event_type, stream_key, global_sequence,
  stored, supported }`, raised before a row's payload is decoded when the row
  states a content type or a revision other than the declaration's. Each
  message names both values. A typed read reports either in the row's place
  and goes on with the rows after it.
- (`nitinol-persistence`): the `envelope` module: `verify(row, expected,
  revision)` (the content type compared as the exact string, then the
  revision), `decode_event::<E>(row)` (verify, then decode through
  `E::Codec`) and `snapshot_is_current::<S>(snapshot)` (snapshot type, content
  type and revision all as `S` declares). Reachable as
  `nitinol::persistence::envelope`.
- (`nitinol-persistence`): `AppendingEvent::of::<E>(sequence, payload,
  occurred_at)`, a row whose path, content type and revision are the ones `E`
  declares.
- (`nitinol-eventsource`): `CodecError::Row(LoadError)`, which an aggregate's
  replay and a projection report a stored row they could not read as, keeping
  a content type mismatch and an unsupported revision apart from a payload its
  codec could not decode.
- (`nitinol-sqlx`): migration 5 adds `content_type TEXT NOT NULL` and
  `revision INTEGER NOT NULL CHECK (revision >= 1)` to `nitinol_journal`, the
  index `nitinol_journal_event_type_revision` on
  `((event_type COLLATE "C"), revision)`, and `snapshot_type`, `content_type`
  and `revision` (with the same check) to `nitinol_snapshot`. Appends, loads,
  snapshot saves and snapshot loads read and write them.
- (`nitinol-store-conformance`): `ENV-1`, run by `verify_deterministic` — the
  content type and revision a row was appended with come back unchanged — and
  `ENV-2`, run by `snapshot::verify` — the snapshot type, content type and
  revision a snapshot was saved with come back unchanged from `load_latest`.
- (`nitinol-contract`): `EventType::try_from_str(&str)`, the view of a runtime
  string when it is a canonical path, refused as an `EventTypeParseError`
  otherwise. It applies the same shape rule as `EventType::new` and
  `MaterializedPath`'s `FromStr`, and does not refuse the reserved namespace.
- (`nitinol-contract`): `MaterializedPath` is the owned form of an
  `EventType`: `Deref<Target = EventType>`, `Borrow<EventType>`,
  `AsRef<EventType>`, `From<&EventType>`, and `ToOwned` on `EventType`
  (`EVENT_TYPE.to_owned()`). Both compare, hash and order as the path's text
  does, so a map keyed by either is looked up with the other without
  allocating, and a row is matched to a declaration with `==`.
- (`nitinol-contract`): `EventType::as_str`, `is_within` (on segment
  boundaries) and `segments`, also reached from a `MaterializedPath` through
  `Deref`.

- (repository): the wire shape of every declaration of the workspace is
  locked under `.nitinol/lock/`, and checked and updated by `niti`, the
  schema lock tool in `tools/niti` (a workspace of its own, published as the
  `niti`, `niti-driver` and `niti-internal` crates). A change of a shape, a
  revision or a content type without a lock update fails the check.

### Changed

- **BREAKING** (`nitinol-contract`): `Codec<T>` has `Format` as a supertrait,
  so every codec type implements `Format` and names its `CONTENT_TYPE`; there
  is no default.
- **BREAKING** (`nitinol-contract`): `Snapshotable::Codec` is removed, and
  `Snapshotable::Snapshot` is bound by `Snapshot`, which names the codec. A
  primitive can no longer be a snapshot value directly; a type that implements
  `Snapshot` is required.
- **BREAKING** (`nitinol-contract`): `EventRegistryEntry` is one declaration:
  a kind, one path, a revision and a content type. `EventRegistryEntry::new`
  and `event_types()` are removed; an entry is built with
  `EventRegistryEntry::event(declared_by, path, revision, content_type)` or
  `EventRegistryEntry::snapshot(...)`, both of which refuse the `nitinol`
  reserved namespace and revision 0, and is read with `declared_by()`,
  `kind()`, `path()`, `revision()` and `content_type()`.
- **BREAKING** (`nitinol-persistence`): `reserved_event!` requires
  `content_type = "..."` after `declared_by`, and takes an optional
  `revision = N` after it.
- **BREAKING** (`nitinol-persistence`): `LoadedEvent.event_type` and
  `LoadError::Decode.event_type` are `MaterializedPath` instead of
  `EventType`. Compare a loaded row with a declared type through
  `MaterializedPath::matches::<E>()` or `matches_type(EVENT_TYPE)`.
  `AppendingEvent.event_type` stays an `EventType`.
- **BREAKING** (`nitinol-persistence`): `EventRegistry::resolve` is removed.
  The registry is keyed by declaration kind and path: an event and a snapshot
  may share a path, and only two declarations of one kind claiming one path
  are refused. `__private::linked_event_registry` is replaced by the public
  `linked_registry`.
- **BREAKING** (`nitinol-sqlx`): `UnknownEventType` is removed. A store parses
  the event type column into a path at its boundary and no longer restores
  rows through the registry; `PostgresEventStore::new` still consults it to
  refuse colliding declarations.
- **BREAKING** (`nitinol-persistence`): every stored row states what its
  payload is. `AppendingEvent` has `content_type: MediaType` and
  `revision: u32`; `LoadedEvent` has `content_type: String` and
  `revision: u32`; `PersistedSnapshot` has `snapshot_type: MaterializedPath`,
  `content_type: String` and `revision: u32`. A literal of any of them needs
  the new fields. The framework fills them from the declaration
  (`E::Codec`'s `CONTENT_TYPE` and `E::REVISION`; `S::SNAPSHOT_TYPE`,
  `S::Codec`'s `CONTENT_TYPE` and `S::REVISION` for a snapshot), so a user
  writes nothing.
- **BREAKING** (`nitinol-persistence`): an `EventStore` implementor stores the
  `content_type` and `revision` of every row it is appended and serves them
  back unchanged (`ENV-1`), and a `SnapshotStore` implementor does the same
  for a snapshot's `snapshot_type`, `content_type` and `revision` (`ENV-2`).
  `LoadError` has two new variants, so an exhaustive `match` on it needs arms
  for them.
- **BREAKING** (`nitinol-persistence`): `reserved_event!` also places the
  constants `CONTENT_TYPE` and `REVISION` in the module it is called in, from
  the values the invocation states; a module that already declares either
  name cannot hold an invocation.
- **BREAKING** (`nitinol-eventsource`): `SystemEvent` has
  `const CONTENT_TYPE: MediaType` (required) and `const REVISION: u32`
  (1 unless stated), which `appending()` writes on every row of the record.
- **BREAKING** (`nitinol-eventsource`): `CodecError` has a new variant, `Row`,
  so an exhaustive `match` on it needs an arm for it.
- **BREAKING** (`nitinol-eventsource`, `nitinol-saga`): an aggregate's replay,
  a projection, a saga's replay, its delivery and its deadline index compare a
  row's content type and revision with the declaration that reads it before
  decoding. A row of another content type or revision stops the replay, is
  not handed to a projector, and refuses the saga's load, instead of being
  decoded. A snapshot whose type, content type or revision is not the one the
  aggregate's snapshot value declares is treated as absent, with one warning,
  and the aggregate replays from its events.
- **BREAKING** (`nitinol-sqlx`): migration 5 adds its columns `NOT NULL` with
  no default, so it fails on a table that already holds rows. Before
  upgrading, move the journal's rows aside and empty the journal and snapshot
  tables, run `migrate`, and put the rows back with `content_type` and
  `revision` filled per `event_type`; `application/octet-stream` at revision 1
  is the value for a row whose format nobody can state, and reading such a row
  stops with `ContentTypeMismatch`.
- **BREAKING** (`nitinol-contract`, `nitinol-eventsource`): `EventType` is an
  unsized view of a canonical path, `#[repr(transparent)] struct
  EventType(str)`, and a declaration is a `&'static EventType`: `Event::EVENT_TYPE`,
  `Snapshot::SNAPSHOT_TYPE` and `SystemEvent::EVENT_TYPE` are
  `&'static EventType`. It is built from one literal,
  `EventType::new("shop.order.Placed")`, which refuses a malformed path and
  the `nitinol` reserved namespace while the constant is evaluated; called at
  run time it panics instead, and a runtime string is read with
  `EventType::try_from_str` or parsed into a `MaterializedPath`.
  `family()` and `type_name()` return the `&Family` and `&TypeName` views the
  path divides into.
- **BREAKING** (`nitinol-contract`): `Family::new`, `TypeName::new`,
  `ParsedEventType`, `MatchesEventType`, `MaterializedPath::matches_type` and
  `MaterializedPath::matches` are removed. Compare a row with a declaration
  with `row.event_type == E::EVENT_TYPE`, and read the components of a path
  with `family()` and `type_name()`.
- **BREAKING** (`nitinol-contract`): `MaterializedPathParseError` is renamed
  `EventTypeParseError`; its variants and messages are unchanged.
- **BREAKING** (`nitinol-contract`): `EventRegistryEntry::event` and
  `EventRegistryEntry::snapshot` take `path: &'static EventType`, and
  `EventRegistryEntry::path()` returns one.
- **BREAKING** (`nitinol-persistence`): `AppendingEvent.event_type` is a
  `&'static EventType`, `AppendObserver::appended` takes
  `types: &[&'static EventType]`, `EventRegistry::lookup` takes the path as
  `&EventType` (a declaration, or `&*row.event_type`), and
  `LoadQuery::by_event_type` takes `&EventType`.
- **BREAKING** (`nitinol-contract`): a segment of an event type path is an
  ASCII letter followed by ASCII letters, digits, `_` and `-`; whitespace,
  control characters and every other byte are refused, by `EventType::new`
  at compile time and by `EventType::try_from_str` and
  `MaterializedPath::from_str` at run time. `EventTypeParseError` gains
  `ForbiddenByte { input, position }` and
  `SegmentNotLedByLetter { input, index }`, which an exhaustive `match` on
  it has to cover.
- **BREAKING** (`nitinol-contract`): the value of a `MediaType` parameter is
  a token (RFC 7230 `tchar`) or a quoted-string; `MediaType::new` refuses a
  bare value holding whitespace, `"` or a byte outside ASCII, such as
  `text/plain; profile=x `. `text/plain; charset="utf 8"` is accepted.

### Fixed

- (`nitinol-macros`): the crate enables syn's `clone-impls` feature itself
  instead of relying on another dependency to enable it. A dependency graph
  in which no other crate enables it, such as one with `thiserror` 2.0.21,
  no longer fails to build `nitinol-macros` with `no method named clone`.

## [0.10.0] - 2026-12-03

### Added

- (`nitinol-runtime`): each process runs inside a `process` tracing span
  carrying its `pid` and, when it has one, its `name`, so the events its
  handlers and hooks emit are tied to it.
- (`nitinol-runtime`): `Failure` and `ProcessContext::fail`, the channel a
  process declares its own failure on, from `on_start`, a handler,
  `on_terminated`, `on_stop` or a driver's `apply`. `Failure::Unavailable`
  (the state is sound but a dependency is missing, with an optional
  `retry_after`) and `Failure::Corrupt` (the state cannot be trusted) carry a
  `source` of the new `BoxError` type, which the runtime logs in the
  process's span, as `WARN` and `ERROR` respectively. The last declaration in
  one handler is the one taken. Under `Restart`, the rebuild waits the
  failure's `retry_after`, and a `stop()` during the wait ends the process
  without a rebuild; `Resume` does not resume a `Corrupt` failure.
- (`nitinol-runtime`): `TerminatedReason::Failed { at, expected, exhausted }`
  and `FailedAt`, which tell watchers that a process ended on a failure it
  declared: where (`Start`, `Running` or `Stop`), whether it was
  `Unavailable`, and whether its `Restart` strategy had used up its restarts.
  A failure declared in `on_stop` does not apply the strategy; it turns a
  `Stopped` or `Timeout` end into `Failed { at: Stop, .. }`.
- (`nitinol-runtime`): `Shutdown`, implemented by `ProcessSystem`, stops every
  process of a system. `shutdown()` refuses every later spawn, sends a stop to
  each process without a parent (a child is stopped by its parent), and
  returns once every process has left, the dead-letter process (after
  handling the dead letters sent from `on_stop`) and the dead-letter stream
  last. A spawn refused this way still returns a proxy, to a process that
  never started: its `state()` is `Stopped`, its `on_start` does not run, and
  `tell`, `ask` and `stop` fail as for a stopped process; a `StreamProps` is
  `Ok` with such a proxy. `shutdown_with_timeout` returns
  `error::ShutdownTimeout`, whose `remaining` names the processes still
  registered, and forces nothing: a later `shutdown()` waits for the rest.
  Dropping a `ProcessSystem` still stops nothing.
- (`nitinol-runtime`): `SystemState` and `ProcessSystem::state`, which read
  `Running` until a shutdown begins, `ShuttingDown` while any process is
  still registered, and `Stopped` once none is.
- (`nitinol-eventsource`): `EventSourceSystem` and `ContingentSystem`
  implement `Shutdown` by shutting down their `ProcessSystem`, and
  `Shutdown` is re-exported so they can be shut down without a direct
  dependency on `nitinol-runtime`.

### Changed

- **BREAKING** (`nitinol-runtime`): a handler's `Receive::Error` no longer
  reaches the `SupervisionStrategy`. It is the reply to the caller of an `ask`
  and nothing more, and the process goes on to its next message; declare a
  `Failure` with `ctx.fail` to have the strategy applied.
- **BREAKING** (`nitinol-runtime`): `Driver::apply` returns `()` instead of
  `Result<(), HandlerError>`, and `error::HandlerError` is removed. A driver
  declares a failure with `ctx.fail`.
- **BREAKING** (`nitinol-runtime`): `TerminatedReason` has a new variant,
  `Failed`, so an exhaustive `match` on it needs an arm for it. A process whose
  `Restart` strategy has used up its restarts now ends as
  `Failed { exhausted: true, .. }` rather than `Stopped`.
- (`nitinol-eventsource`, `nitinol-saga`): a poller or partition whose read
  panics ends `Poisoned` and is not rebuilt; the `Restart` strategies they ran
  under are gone. A projector whose poller panicked ends
  `Failed { expected: false }`, and the projection activator does not activate
  it again for that end. A saga manager whose source partition panicked ends
  `Failed { expected: false }`.
- (`nitinol-eventsource`): a projector that cannot load its projection's
  offset ends `Failed { at: Start, expected: true }`, and the projection
  activator activates it again once its poll interval has passed. The journal
  is not read until the offset is known, where before the projector read it
  from the start and loaded the offset again with each batch.

### Fixed

- (`nitinol-runtime`): a process whose handler or hook panics no longer stays
  behind as a zombie. Its watchers receive `Terminated { why: Poisoned }`, its
  children are stopped, it leaves the registry and its state reads `Stopped`;
  `on_stop` is not called and the process is not restarted. When a process
  stops for any reason, including a normal `Stop`, an `ask` it still holds in
  its stash is answered `ReplyDropped`, so a child blocked on such an ask no
  longer keeps its parent from stopping.

## [0.9.0] - 2026-11-25

### Added

- (`nitinol-eventsource`): `AggregateProps::with_idle_timeout` sets an
  `IdleTimeout` on the activation these props start, overriding the system
  default; a passivated aggregate is replayed by the next `ask`. `IdleTimeout`
  is re-exported from `nitinol-eventsource` and `nitinol::eventsource`.
- (`nitinol-eventsource`): a projection activator, one per `EventSourceSystem`
  and started with it, keeps every projection spawned on
  the system and starts its projector again when an event it follows is
  appended, so a projector may passivate. Projectors stay top-level processes
  that the activator watches, each reading its own offset as it starts.
  Appends through the system's own journal wake a projector at once; appends
  by other writers are found by a watcher that reads the journal every 10 s
  from where it stood when the first projector was spawned, set with
  `EventSourceSystemBuilder::with_projection_watcher_interval` or turned off
  with `EventSourceSystemBuilder::without_projection_watcher`. The watcher
  keeps no position in the offset store. `EventSourceSystem::event_store` is
  the system's journal, observed by the activator.
- (`nitinol-eventsource`): `ProjectorProps::with_idle_timeout` sets the idle
  timeout a projector stops on; it defaults to the system default. A
  passivated projector is rebuilt from its producer and catches up from its
  offset.
- (`nitinol-persistence`): `AppendObserver`, and `Journal::observed_by`, which
  reports every append a journal accepts to an observer. The observer is
  async and awaited inside the `append` call; it is told the stream `key`, the
  `AppendOutcome` the backend assigned, and the event `types` in the order
  appended — not the events, so an observed append does not copy its batch.
- (`nitinol-runtime`): `ProcessState` and `ProcessProxy::state`, which reads
  whether a process is `Starting`, `Running`, `Stopping` or `Stopped`.
- (`nitinol-runtime`): `ProcessWaker`, `Driver::attach_waker` and
  `ProcessContext::waker`. The lifecycle hands every process's driver its
  waker, so a handler that calls `ctx.waker().wake()` has a driver that
  honours it stop waiting and deliver its next event at once; drivers that do
  not override `attach_waker` are unaffected.
- (`nitinol-persistence`, `nitinol-sqlx`, `nitinol-store-conformance`):
  `EventStore::head` and `Journal::head` answer the highest `global_sequence`
  the store has assigned, or `None` if it has assigned none, under the clauses
  `HEAD-1` and `HEAD-2`; `InMemoryEventStore` and `PostgresEventStore`
  implement it, the latter off the existing global-order index, and
  `verify_deterministic` checks both clauses. `head` is a required method with
  no default implementation, so every `EventStore` implementor has to add it.

### Changed

- **BREAKING** (`nitinol-eventsource`): `EventSourceSystemBuilder::build` is
  async: `.build().await` returns the `EventSourceSystem`. It starts the
  system's projection activator, so the activator runs from the build rather
  than from the first projector spawn.
- (`nitinol-eventsource`): `ProjectorProps::spawn` returns a `ProjectorHandle`
  instead of the projector process's `ProcessProxy`; `is_active` reports
  whether a projector runs and `stop` takes the projection out of the system
  and waits for its projector to end. Spawning a projection id the system
  already has joins it rather than starting a second projector.
- (`nitinol-eventsource`): `ProjectorProcess` is no longer public.
- (`nitinol-eventsource`): `ProjectorProps::spawn` no longer panics when the
  offset store fails to load the projection's offset; the projector loads it
  again with each batch its poller reads, and projects nothing until a load
  succeeds.

### Fixed

- (`nitinol-eventsource`): a projector stopped by the system default idle
  timeout is no longer lost. Its poller hands it nothing on an empty read, so a
  quiet journal looked like idleness and the projector died with nothing to
  revive it; the projection activator now starts it again when an event it
  follows is appended.
- (`nitinol-eventsource`): an `AtMostOnce` projection whose offset save fails no
  longer runs the batch's handlers; the batch is redelivered, so a projector
  that stops and starts again does not handle the same event twice.
- (`nitinol-runtime`): a process closes its mailbox as soon as it starts
  stopping, so an `ask` waiting there returns `AskError::ReplyDropped` and a
  later `tell` / `ask` goes to the dead letters. A child that asks its parent
  from inside a handler no longer deadlocks the parent stopping and waiting
  for it.

## [0.8.0] - 2026-11-17

### Changed

- (`nitinol-sqlx`): migrations are recorded in `nitinol_migrations` instead of
  sqlx's default `_sqlx_migrations`, so an application can run its own
  `sqlx::migrate!()` against the same database. A database migrated by an
  earlier version needs its rows moved once:

  ```sql
  CREATE TABLE nitinol_migrations (LIKE _sqlx_migrations INCLUDING ALL);
  INSERT INTO nitinol_migrations SELECT * FROM _sqlx_migrations WHERE version IN (1, 2, 3, 4);
  DELETE FROM _sqlx_migrations WHERE version IN (1, 2, 3, 4);
  ```

## [0.7.2] - 2026-11-16

### Added

- (`nitinol-eventsource`): `AggregateProxy::ask_with_retry`, which repeats an
  `ask` under a `RetryPolicy` while it fails with a `Transient` error, deciding
  the command again against the stream's current state each time.
  `RetryPolicy` (attempt bound, initial backoff, multiplier; 3 / 100 ms / 2.0
  by default) is public and reachable as `nitinol::eventsource::RetryPolicy`.

## [0.7.1] - 2026-11-15

### Fixed

- (`nitinol`): The README's feature table now links to each member crate on
  docs.rs, and the install snippet names `0.7`.

## [0.7.0] - 2026-11-14

### Added

- (`nitinol-persistence`): `LoadQuery::into_untyped`, which brings a
  `LoadQuery<Typed<E>>` down to the `LoadQuery<Untyped>` a store receives: the
  same conditions, with `E`'s path as the prefix.
- (`nitinol-persistence`): `From<LoadQuery<Typed<E>>> for LoadQuery<Untyped>`,
  the same conversion as `LoadQuery::into_untyped`.

### Changed

- **BREAKING** (`nitinol-eventsource`): `DurableStreamProxy::subscribe_from` no
  longer returns `Result`; it has no failing path.

### Deprecated

- (`nitinol-persistence`): `LoadQuery::erase`, renamed to
  `LoadQuery::into_untyped`. The old name is kept for this release and is to
  be removed in the next minor.

## [0.6.0] - 2026-11-11

### Added

- (`nitinol-persistence`): `store::TypedLoad`, a sealed extension of every
  `EventStore` — `dyn EventStore` and `Journal` included — whose
  `read(query: LoadQuery<Typed<E>>)` serves the rows of one event type read
  back through `E::Codec`, as `store::TypedEventStream` items of
  `store::TypedEvent<E>` (the row's stream key, stream sequence, global
  position and instant, and the decoded `event`). The query is built by
  `LoadQuery::of::<E>()`, so the type is named once, by the query, and `E` is
  inferred from it. `LoadQuery::erase` hands the store the same conditions
  with `E`'s path as the prefix, so the store selects the type, and a query
  naming another prefix cannot be written. Rows of a deeper declaration that
  the path reaches are left out by comparing `event_type`. Its clause is
  `LOAD-2`, derived from `LOAD-1` rather than owed by a backend, so
  `nitinol-store-conformance` does not hold it. It reads once under the
  store's conditions; it is not a search API and does not follow the journal.

- (`nitinol-persistence`): `LoadQuery::with_stream`,
  `LoadQuery::with_event_type_prefix`, `LoadQuery::with_from_global` and
  `LoadQuery::with_from_stream_sequence`, which add their condition to a query
  and keep the ones it already carries, as `with_limit` does. The constructors
  stay. `LoadQuery` is generic over the type it reads as, `T = Untyped` by
  default (`Untyped` and `Typed<E>` are exported beside it), and it is no
  longer built with a struct literal: a query is built with the constructors
  and the combinators.

- (`nitinol-persistence`): `LoadError::Decode { event_type, stream_key,
  global_sequence, source }`, what a typed read serves in the place of a row
  whose payload the event type's codec could not read, with the codec's own
  error as its source. The rows after it are still read.

- (`nitinol-eventsource`): `error::MissingSnapshotSlot`, and an `Activation`
  variant carrying it on `AskError`, `TellError`, `ExecError` and
  `SnapshotSaveError`. It is how a reference reports that its aggregate cannot
  be activated at all: the aggregate's `Recover` is `Latest` and the
  deployment it was resolved on holds no snapshot slot. Only a
  `ContingentSystem` (`EventSourceSystem::to_contingent`) can answer it; on a
  typed system the same wiring is still a compile error. Nothing is activated
  for such a reference, the stream is not replayed in place of the missing
  snapshot, and every dispatch through it answers the same error.
  `AskError::retryability` reads `Activation` as `Permanent`.
  `TellError::retryability` is new and reads `Send` as `Transient` and
  `Activation` as `Permanent`, as `AskError` does.
  `MissingSnapshotSlot` is re-exported from the crate root and from
  `nitinol::eventsource` and `nitinol::eventsource::error`.

- (`nitinol-eventsource`): `system::ContingentSystem`, a non-generic,
  cheap-clone view of an `EventSourceSystem` that names no store type, and
  `EventSourceSystem::to_contingent`, which is how one is obtained. It shares
  the typed system's node — the same process system, aggregate registry,
  journal and snapshot persistor — and carries whether the deployment holds a
  snapshot slot as a value. It offers `aggregate_proxy`, `spawn_aggregate`,
  `event_store`, `snapshot_store` (an `Option<Album>`, the one place the
  missing guarantee is visible) and `process_system`, and nothing that relies
  on a slot's bound: no `snapshot_persistor`, no `aggregate_props` and no
  `persistence`. A clone keeps the same journal and the same answer about the
  snapshot slot. Re-exported as `nitinol::eventsource::system::ContingentSystem`.

- (`nitinol-eventsource`): `RecoverOnContingent<A>`, the sealed bound the
  `ContingentSystem` entry points carry. Both recovery markers implement it:
  `Never` answers no recovery, and `Latest` answers one built from
  `snapshot_store()` or `MissingSnapshotSlot` where the deployment holds none.
  Re-exported from the crate root and from `nitinol::eventsource`.

- (`nitinol-persistence`): `Store::snapshot_slot`, a provided method answering
  the snapshot slot a store holds as a value, `None` by default. A store that
  implements `SnapshotSlot` answers `Some` with the album `snapshots()`
  answers. `InMemoryStore`, `CustomStore<Album, _, _>` and
  `nitinol_sqlx::PostgresStore` do. A third-party store implementing
  `SnapshotSlot` has to override it as well, or the `ContingentSystem` taken
  from its system refuses every `Recover = Latest` aggregate.

- (nitinol-eventsource): `AggregateProxy::snapshot()`, the save side of
  `Recover = Latest`. It exists only on an aggregate whose `Recover` is
  `Latest` and which is `Snapshotable`; on a `Recover = Never` aggregate the
  call does not compile. The caller passes nothing: the activation captures
  its state with `Snapshotable::capture`, writes it with
  `Snapshotable::Codec`, and saves it at the sequence it is at through the one
  persistor the system distributes — the one a later activation recovers
  from. The request goes through the activation's mailbox, so commands sent
  before it are applied first and the payload and the sequence describe the
  same moment. It answers the sequence it saved at; an activation that has
  appended nothing is saved at sequence 0. `SnapshotSaveError` reports why the
  call did not answer a sequence: `Encode` (the codec could not write the
  state; nothing was handed to the persistor), `Persist` (the persistor
  returned an error while saving) or `Send` (no answer came back from an
  activation; the reference resolves a live one on the next call).

- (nitinol-eventsource): `ProjectorProps::with_batch_limit(NonZeroUsize)` and
  `DEFAULT_BATCH_LIMIT` (1000). A projector reads at most that many records
  from its journal at a time, and what one read returns is the batch it
  settles as one unit — one offset save, and under `ExactlyOnce` with a
  `TxProvider` one transaction — so the limit is also the most one transaction
  carries. Like `with_poll_interval` it can be named from any state of the
  builder before `spawn`, on both the props `ProjectorProps::new` builds and
  the ones `EventSourceSystem::projector_props` hands out. A read that came
  back full and settled whole is followed by the next one at once rather than
  an interval later, so a backlog is read back to back. The limit is asked of
  the journal: a store that returns more has all of it applied as one batch.

- (nitinol-eventsource): `ProjectorProps::with_poll_interval(Duration)`. A
  projector's cadence can now be named, from any state of the builder before
  `spawn` and on both the props `ProjectorProps::new` builds and the ones
  `EventSourceSystem::projector_props` hands out. The interval is the wait
  between one read of the journal and the next; props that name none read at
  `DEFAULT_POLL_INTERVAL` (250 ms), as before. It is the projector's
  counterpart of the saga side's `Subscription::with_poll_interval` and
  `SagaDeliveryProps::with_poll_interval`.

- (nitinol-saga): the read-side deadline index. A saga type whose alphabet
  declares a `#[subscribe(deadline)]` variant is now hosted with it: `host` /
  `spawn` starts one top-level process per partition beside the manager and the
  delivery host, sharing the delivery host's `with_partitions` count (a saga is
  assigned by the same `partition_of`) and its `with_delivery_poll_interval`
  cadence. A saga type that declares no deadline starts none.

  Each partition reads every saga's `nitinol.saga.schedule` and
  `nitinol.saga.lifecycle` facts in global order, each event type with a cursor
  of its own, and holds the deadlines they leave pending: a `scheduled` fact
  replaces the deadline of the same timer name, `cancelled` and `fired` remove
  it, and `ended` removes every deadline of that saga. When one falls due it
  asks the manager for that instance, and goes on asking on every tick until a
  `fired`, `cancelled` or `ended` fact takes the deadline out. The instance is
  brought back the way any activation brings it back — replay, re-arm on the
  resident scheduler, and the firing reaching `handle` — so a pending deadline
  now reaches `handle` after a restart, or on another system over the same
  store, even when nothing upstream ever names that instance again. The index
  decodes no deadline message and delivers nothing.

  The index records no position: it is a cache of the schedule facts, rebuilt
  from the start of the journal whenever a partition starts or is restarted by
  supervision. Asking the store by those two event types alone keeps the
  rebuild proportional to the schedule and lifecycle facts rather than to the
  upstream's history.

  New surface: `SagaHostProxy::deadline_index()` answers a
  `SagaDeadlineIndexProxy` (its `pids()`, one per partition) or `None` for a
  saga type with no deadline, and `DeclaresDeadline::MESSAGE_TYPE` names the
  deadline message type a saga type's schedule facts carry. The index reports
  `"saga deadline index rebuilt"` (`message_type`, `partition`, `count`) once
  per partition start and `"saga deadline index requested activation"`
  (`message_type`, `partition`, `saga_id`, `timer`, `due_at_unix_millis`) for
  each request through `tracing`.

  Every saga type's schedule facts share one event type, and the deadline
  message type they name is what tells them apart, so a
  `DeadlineMessage::TYPE_NAME` is one per saga type: two saga types declaring
  the same one each have their index ask for the other's instances.

- (workspace): criterion benchmarks for the single-node paths, and
  `BENCHMARKS.md` beside them. `nitinol-persistence/benches` measures
  `InMemoryEventStore::append` (one record, and a batch of a hundred) and
  `load` by stream and from the global order over streams of 1, 100 and 1000;
  `nitinol-eventsource/benches` measures bringing an aggregate back by replay
  and from a snapshot at the same three lengths, and a projection catching up
  with a stream written before it existed; `nitinol-saga/benches` measures one
  trip from a placed order through a saga's decision to the reservation a
  delivery host carries to an inventory, with both poll intervals named;
  `providers/nitinol-sqlx/benches` measures `PostgresEventStore::append` and an
  offset save inside the caller's transaction.

  Run with `cargo bench -p <crate>`. The provider's benchmarks need a
  `DATABASE_URL`: with none they say so on stderr and exit successfully,
  having registered no benchmark — a database started per run measures that
  database's cold caches rather than this backend.

  No library gained a dependency: criterion is a dev-dependency, defined once
  in the workspace's `[workspace.dependencies]` with `plotters` and `rayon`
  left out, so there are no HTML reports and the licence closure stays inside
  the set `deny.toml` allows. `BENCHMARKS.md` carries what each benchmark
  times, how to save and compare a baseline, the first measurements taken and
  the machine they were taken on, and how to reach a flame graph or
  tokio-console from here.

- (`nitinol-sqlx`): a second bench target, `postgres_system`, in
  `providers/nitinol-sqlx/benches`. It measures bringing an aggregate back out
  of Postgres by replay and from a snapshot over streams of 1, 100, 1000 and
  10000, and an `ExactlyOnce` projector catching up with a stream of 100 and of
  1000 in events per second; `BENCHMARKS.md` records what it was run on and the
  numbers it gave.

- (`nitinol-sqlx`): `PostgresSnapshotStore`, a `SnapshotStore` over a Postgres
  table, and the migration `0004_create_snapshot.sql` that creates it. The
  table is part of the crate's schema, so `PostgresEventStore::migrate` applies
  it with everything else and there is no second migration step to forget.

  One aggregate is one row, keyed by the aggregate alone: a save replaces the
  snapshot before it rather than accumulating beside it, so `load_latest`
  answers with the save that came last. That holds for a save at a position the
  stored snapshot has already reached, or behind it — the `SnapshotStore`
  contract leaves that clause to a backend, and this one answers it the way
  `InMemorySnapshotStore` does, so moving a deployment between the two does not
  change how its snapshots behave. `created_at` is stored as the caller handed
  it over, the way an event's `occurred_at` is.

- (`nitinol-sqlx`): `PostgresStore` implements `SnapshotSlot`, so it is now this
  backend as **every** slot — the journal, the snapshot store and both offset
  slots — over one database.

  An aggregate whose `Recover` is `Latest` requires the system it is spawned on
  to hold a snapshot slot, so such an aggregate now compiles on an
  `EventSourceSystem<PostgresStore>` with no second backend beside it. A
  deployment on Postgres that previously had to name each handle in a
  `CustomStore` to have snapshots at all can name one store; mixing backends
  stays possible and is now a choice rather than the only way.

- (`nitinol-saga`): `SagaDeliveryProxy<S>: Clone` and `SagaHostProxy<S>: Clone`,
  so both halves of the handle a hosted declaration answers with are shared by
  cloning rather than by being wrapped.

  A clone names the host it was taken from: the same manager process, so
  `manager().stop()` through any clone stops the one manager, and the same
  running partitions, so a position moved with `delivery().advance_offset`
  through one clone is the position every other clone reads. Nothing is
  re-spawned, and dropping a clone still stops nothing.

- (`nitinol-saga`): `SagaHostProxy<S>` is the handle one hosted saga
  declaration answers with, and reaches both halves it started:
  `manager() -> &SagaManagerProxy<S>` and `delivery() -> &SagaDeliveryProxy<S>`,
  which is where the operator entries `delivery_id` and `advance_offset` are.

  Stopping is asked for half by half, because the halves outlive each other for
  a reason: `manager().stop()` takes the deciding side down — its upstream
  pollers and its resident instances with it — and leaves the delivery host
  running, since a decision that was journalled is owed to its target whether or
  not the instance that made it is still resident. A delivery host has no stop
  at all, which is the contract `SagaDeliveryProxy` already carried. Dropping
  the handle stops nothing.

- (`nitinol-saga`): the delivery host's settings are named on the builder
  `SagaSystemExt::host` hands back —
  `SagaManagerProps::with_delivery_id(SagaDeliveryId)`,
  `with_partitions(NonZeroUsize)` and
  `with_delivery_poll_interval(Duration)` — with the same defaults
  `SagaDeliveryProps` has, which is still where each one's contract is written
  down.

  `with_delivery_poll_interval` is the delivery side's cadence, on the saga's
  own decisions. How often an observed *source* is asked is that source's own
  `Subscription::with_poll_interval`, named per source on `observing`.

- (`nitinol-saga`): `SagaSystemExt::Store` is the hosting system's own store
  type, and `SagaHosted<S, St>` is the typestate the system-first builder starts
  in — it carries that system, which is why both are public and re-exported.
  Carrying the store type rather than erasing it is what keeps the saga-offset
  slot a requirement of the returned props' `spawn`, exactly as it is of the
  props-first form's.

- (`nitinol-persistence`): the journal and the snapshot store a supplier hands
  out are named types — `store::Journal` and `store::Album` — so a wiring point
  holds the store a deployment registered rather than a handle the framework
  made for it.

  What is inside each is the registered backend's own clone with its type
  erased: a `Box<dyn EventStore>` and a `Box<dyn SnapshotStore>` behind a
  newtype that is `Clone`, `Debug` and `Send + Sync + 'static`. Erasing a
  backend is `Journal::from(backend)` and cloning a journal is
  `Journal::from(&journal)`; there is no third constructor. `append` and `load`
  on a journal, and `save` and `load_latest` on an album, are inherent methods
  handing the call to the registered store and its answer back, so a handle
  reads the way the store it came from does.

  Neither implements the trait it erases, and that is what makes two things
  true at once. `impl<E: EventStore + 'static> From<E> for Journal` stands
  beside `core`'s reflexive conversion rather than overlapping it, so one entry
  point accepts a backend handle *and* a journal; and erasing an erased handle
  is a type error instead of a `Box<Box<_>>`.

  `impl Store for Journal` is the store that holds the journal alone, which is
  what `nitinol_eventsource::system::SystemHandle` names. It implements no slot
  beyond the journal, so wiring that needs a snapshot store or an offset store
  is still refused while it is compiled (`PRV-3`) rather than at the first save.
  (`SystemHandle` has since been removed in favour of `ContingentSystem`; see
  the `SystemHandle` entry under Changed. `Journal` is still the store holding
  the journal alone.)

- (`nitinol-persistence`): `store::EventStoreClone` and
  `store::SnapshotStoreClone` carry a store's own `Clone` through the erasure.

  Each has one method, `clone_box`, implemented once by a blanket
  `impl<T: EventStore + Clone + 'static>` and its snapshot counterpart, and used
  by `impl Clone for Box<dyn EventStore>` and `impl Clone for Box<dyn
  SnapshotStore>`. They are supertraits of `EventStore` and `SnapshotStore`, so
  a backend author derives `Clone` and writes nothing else; they are public only
  because a public trait's supertrait has to be. No `dyn-clone`-style dependency
  is taken on for it — what such a crate generates is this.

- (`nitinol-persistence`): one supplier hands out the stores a deployment runs
  on, so an operator names each logical destination once instead of handing the
  same store to every wiring point by hand.

  Three responsibilities, kept apart. `provider::Store` is the storage itself,
  as one cloneable handle: it owes the journal, and `provider::SnapshotSlot`,
  `provider::ProjectionCheckpointSlot` and
  `provider::DeliveryCheckpointSlot` are the slots beyond it. A store with no
  resource for a slot does not implement that slot's trait, so the wiring
  needing it does not compile — a store nobody configured cannot be relied on,
  and cannot be filled quietly from somewhere else either.
  `provider::CustomStore` is the assembly a mixture is written down in:
  `CustomStore::builder()`, then `eventstore` for the journal and one of
  `snapshot` / `projection_checkpoints` / `delivery_checkpoints` /
  `checkpoints` per further slot, each existing only while that slot is
  `Unprovided`, and `build` existing only once a journal has been named.
  `checkpoints` names one handle for both checkpoint slots, which is the
  single-table deployment. `store::InMemoryStore` is every slot over the
  in-memory reference stores, and `provider::PersistenceProvider::new(store)`
  is what distributes whichever of them the store holds to the framework's
  wiring.

  The handles themselves are now `Clone`, and cloning one names the same data
  region: `store::InMemoryEventStore`, `store::InMemorySnapshotStore` and
  `store::InMemoryCheckpointStore` share their state, while `Default` still
  constructs a destination of its own. A store that is not a cloneable value of
  its own is named through an `Arc`, which the three store traits now implement
  for `Arc<T>` — the `Tx` of a checkpoint store included, so a projector's
  transaction stays visible through it.

  The clauses a store reproduces are labelled the way the other store contracts
  are and stable in the same sense. `PRV-1`: distribution and duplication are
  idempotent — for every slot held, handles taken twice from one store, from a
  clone of the store handle, and from a supplier over either, reach one set of
  records. `PRV-2`: identity is of the data region rather than of the
  connection, so sharing a pool is neither necessary nor sufficient and the
  pool half is the implementor's obligation rather than a suite's to judge.
  `PRV-3`: a mixture of backends is assembled explicitly or not at all.
  `PRV-4`: a projection's position and a delivery host's progress are two
  slots, independently configured, initialised and recovered — naming both with
  one handle is allowed, and what keeps them apart there is the key each
  consumer renders. `PRV-5`: **a supplier is not a transaction** — one store is
  not one atomic unit, and there is no transaction spanning the journal, the
  snapshots and the checkpoints, nor spanning the two checkpoint slots. The
  atomic units stay the ones stated elsewhere (`OCC-3`, and `CKP-6` driven by a
  projector's transaction provider), and `PRV-5` is stated because the name
  invites the opposite reading. It is the one clause no test fixes, and says so
  with the reason.

> **Note on the entries below.** Several of them refine the saga's outbox push
> delivery and its persistent dead letter queue — `SagaEffect::tell_intent`,
> the `EnqueuePolicy` filter, the crash-restart factory, the DLQ pull API and
> the records behind them. Both mechanisms are **withdrawn** in this same
> release; see the two "withdrawn" entries under *Removed*, which supersede
> every earlier mention of them here. Nothing they describe reaches 0.5.0.

- (`nitinol-store-conformance`): `provider::verify` puts a whole store through
  its clauses, beside the per-store suites. A backend implements
  `provider::ProviderUnderTest` — a `bring_up` handing back a `Store` holding
  nothing, as the other suites take a single store — and the per-slot entry
  points (`verify_event_store`, `verify_snapshot_store`,
  `verify_projection_checkpoints`, `verify_delivery_checkpoints`) each observe
  `PRV-1` for that slot across a repeated take *and* across a clone of the
  store handle, then delegate to the store contract behind it — so a backend
  holding one slot runs that slot's entry point and owes the others nothing.
  The clone path is read rather than left to the `Clone` bound, because a
  `Clone` that constructs fresh state satisfies the bound and still splits the
  deployment in two. `verify_checkpoint_independence` is `PRV-4`, read as "each
  slot keeps the answer filed under its own key" — which is what a single-table
  deployment satisfies. The crate still depends on no async runtime.

- (`nitinol-sqlx`): `PostgresStore::new(pool)` assembles this backend as one
  `Store` — the journal and both checkpoint slots over one database, the two
  checkpoint slots answering with one store over one table. `PostgresEventStore`
  and `PostgresCheckpointStore` are `Clone`, copying the pool handle, so a clone
  reaches the same rows. The snapshot slot is left unimplemented, because this
  crate has no Postgres `SnapshotStore`: wiring that needs snapshots is refused
  while it is compiled, rather than filled from a different backend behind the
  operator's back. The supplier conformance entry points are run against it
  where a database can be reached.

- (`nitinol-saga`): a delivery host carries what a saga decided to the
  aggregates it addressed, as a partitioned pull consumer of the saga's own
  stream.

  `Saga::dispatch` is the declaration: a pure associated function from one of
  the saga's own events to the commands it implies, each with the stream key it
  is addressed to. It is the counterpart of `Saga::apply` — that one says what
  a decision means to the saga, this one what it means for everybody else — and
  it is defaulted, so a saga written before it existed keeps compiling and
  delivers nothing. `SagaDeliveryProps` starts the host that consumes it;
  polling, the cursor, the recorded progress, holding and backing off are the
  framework's, and the receiving aggregate needs nothing of the host's on it.

  The subscription is the declared event type as a store-side prefix together
  with the position finished with, so a host of a saga type crosses every
  instance of it — one stream per instance — and no row of another type is
  fetched to be discarded. Delivery is by `ask`, because the receiver's answer
  is the only thing that says a command was carried out: a refusal is observed
  and held, and a collision with an aggregate that already exists is **not**
  read as success, since what such a collision carries says nothing about which
  operation took the position.

  A record counts as finished only once every delivery it implied has landed,
  and nothing is ever passed over for failing — a transient failure is retried
  with a growing pause, a permanent refusal is held and reported with the
  partition, position, target and classification an operator needs.
  `SagaDeliveryProps::with_partitions` spreads the subscription over
  independent processes keyed by `hash(stream key) % N`, so an instance's
  decisions stay in order in one partition and a hold stops that partition
  alone; each has its own recorded progress.
  `SagaDeliveryProxy::advance_checkpoint` is the way past a hold, and it is
  deliberately a person's to take: it declares that the deliveries passed over
  will not be made. `with_poll_interval` and `with_delivery_id` are the other
  deployment choices; the identifier otherwise derives from the declared event
  type. Delivery is at-least-once with no mode to choose, and the host runs
  beside the existing tell path rather than replacing it.

- (`nitinol-persistence`): `SnapshotStore` and `CheckpointStore` now state
  behavioural clauses of their own, labelled the way `EventStore`'s OCC clauses
  are and stable in the same sense. `SNAP-1` … `SNAP-4`: an aggregate nothing
  was saved for is a condition rather than a failure, one save reads back whole
  — the position and the state it was taken at, together, never a pair no save
  wrote — the save that came last is what a load answers with, and one
  aggregate's snapshot is never another's. `CKP-1` … `CKP-6`: never started is
  not the same as at zero, a saved position is what a load answers with, a move
  forward is taken however far it reaches, a save that is not a move forward is
  the backend's to answer, the rendered key is the whole of what a store is
  told — reserved-namespace keys included — and a save handed a transaction
  belongs to it.

  Each clause names what fixes it, and the two that no suite can fix say so
  with the reason: `CKP-4` because the contract leaves two answers open and
  `CheckpointError` has no variant that would tell them apart, `CKP-6` because
  a kit can make no backend's transaction. Both are fixed by the tests of a
  backend that has one.

  What the clauses fix is each store alone. Settling a projection's result and
  the checkpoint covering it in one transaction is a contract of a store *and*
  the projector driving it, and the trait documentation says so and names where
  that is fixed instead.

- (`nitinol-store-conformance`): the snapshot and checkpoint clauses as suites,
  beside the OCC one. `snapshot::verify` has one entry point and no concurrency
  half, because the framework's only consumer of a snapshot store serialises
  every call through one process; `checkpoint::verify_deterministic`,
  `checkpoint::verify_under_concurrency` and `checkpoint::verify` keep the same
  division the OCC suite does, the concurrent half putting several writers
  under keys of their own at once — which is how a partitioned delivery host
  reaches a store, and the one path that puts a provider's connection pool
  under more than one writer. A provider implements
  `snapshot::SnapshotStoreUnderTest` or `checkpoint::CheckpointStoreUnderTest`
  and keeps the existing conventions: a `bring_up` that hands back a store
  holding nothing, and the caller's own runtime borrowed through `Executor`.
  The crate still depends on no async runtime. The in-memory reference stores
  and the Postgres `CheckpointStore` are run through them.

- (`nitinol-persistence`): `EventStore::load` now states `LOAD-1` — a query's
  conditions are a conjunction, so an event-type prefix and a global position
  named together serve what satisfies both, in ascending global order, and the
  position includes the row it names. `nitinol-store-conformance` runs it
  against any backend, from both directions: a prefix every stored row is
  within still excludes the rows below the position, and a prefix no stored row
  is within serves nothing whatever the position.

- (`nitinol-sqlx`): an index on the journal's event type together with its
  global position (`0003_index_journal_event_type.sql`), which is what a
  consumer of one event type asks against. The prefix condition is now asked as
  a half-open range over the column rather than as a function of it, because a
  function of a column cannot reach an index; the range selects exactly the same
  rows, and `COLLATE "C"` — named both in the statement and on the index — is
  what makes that so, since the adjacency of the separator and the byte above
  it is a fact about bytes rather than about a locale.

- (`nitinol-saga`): a saga records the upstream positions it has consumed on its
  own journal, so de-duplicating its input stops being the user's job.

  `nitinol.saga.consumed_position` is a reserved record naming one upstream
  stream and the highest sequence of it the saga has consumed. One `handle`
  call can reach the store as more than one atomic append — a `CancelSchedule`
  or `End` is a boundary the interpreter never merges across — so the position
  rides only the append that closes the input's interpretation out, and is
  never durable before every append that input required is. The position goes
  last in the batch it does ride, which is what leaves every `tell_id` equal to
  the stream sequence of its own `TellRequested` marker.

  Replay rebuilds those positions from the journal alone — highest per source
  wins, and a row that cannot be read is skipped rather than read as a position
  of its own. A redelivered record at or below the position recorded for its own
  source is then dropped before `Saga::handle`, so a saga whose `handle` is not
  idempotent is covered too. A stream subscription additionally resumes past the
  folded position, which takes restart cost off the length of the upstream
  history; the configured `after` still holds as a floor, and a `Global` cursor
  is left exactly as configured, since a per-source sequence cannot be
  translated into a store-wide ordering.

  Where the guarantee stops is deliberate and stated on `Saga::handle`: an
  input is consumed only once *every* append it required has landed, so a
  decision can be durable while its input is not — the reverse never happens.
  A batch that never landed writes no position (its input is handled again,
  at-least-once), and when the append that never landed comes before the one
  that would have closed the input out, that later append is withheld too,
  closing marker included: `End` never durably terminates a saga around a
  decision that input owes but no store holds. A record is also consumed
  without ever producing a `handle` decision at all: one whose upstream bytes
  fail to decode, one that arrives while an earlier correlated record is
  already draining to a dead letter, and one for which `handle` returns an
  error, are each settled by a dead-letter append that carries the same
  position instead, so none of them is redelivered to `handle` either. The
  dead letter that reports a failed persist batch is the exception: it
  deliberately carries no position, because the batch that would have
  carried one is exactly what never landed. An effect that writes nothing
  else still commits a consumed-position-only append when its input has one
  pending, so a no-op decision is not redelivered either; only the entry
  points with no input to consume — a timer firing, and the tell-failure
  hook — commit no position, because they have none to commit. A manager's
  shared cursor is unchanged — it is shared by every instance it fronts, so no
  one instance's position can speak for it — and each instance still drops what
  it has consumed.

  One consequence is worth stating for callers who leaned on redelivery: work an
  interrupted incarnation left unfinished is no longer re-driven by the upstream
  record arriving again, because that record is consumed. It is re-driven by the
  outbox markers the same append made durable — a tell still pending at a restart
  is re-dispatched from its own marker, which is what the fan-out and
  idempotent-receive examples now demonstrate.

- (`nitinol-runtime`): `ProcessSystem::spawn_resident::<P>()`, which resolves a
  process by its type rather than starting one — the mechanism a crate needs to
  keep a singleton of its own running inside a system.

  A type opts in by implementing `Resident`, whose one method states the `Props`
  it is started from. The first ask starts that lifecycle; every later ask
  through the system, or through any clone of it, hands back a proxy to the same
  process, and callers racing on the first ask converge on one lifecycle rather
  than one each. This is the complement of `spawn`, which stays what it was: a
  lifecycle call that starts a process every time and never resolves a running
  one.

  A resident is persistent, and `spawn_resident` is what makes it so — neither
  the system default idle timeout nor an `IdleTimeout` the declaration set for
  itself will reap it. That the guarantee lives in the call and not in the
  declaration is what lets a resident's author leave idling alone instead of
  having to remember it.

  The runtime supplies the mechanism and no residents: it names no resident type
  of its own, so the crate that declares one keeps its own dependency direction.
  The dead-letter stream and process the runtime already keeps alive are
  unchanged and are not routed through this API.

- (`nitinol-macros`, `nitinol-persistence`): a declaration now claims its
  canonical path with an exported symbol, so two declarations claiming one path
  fail the build instead of reaching a deployment.

  `#[derive(Event)]` writes one symbol per declaring type, named
  `_nitinol_event_` followed by the path itself. Within a crate the second
  declaration is `error: symbol ... is already defined`, reported at the derive
  that wrote it; across crates it is the linker's duplicate-symbol error. The
  encoding is injective — `shop.registry.sub.Leaf` and `shop.registry_sub.Leaf`
  are two symbols, not one — and stays inside the character set a linker
  accepts: a byte that is not ASCII alphanumeric, `_` or `.` is written as `..`
  and two hex digits, which no path produces on its own. The symbol carries the
  path and nothing else, so what a linker error and a debugger have to show
  stays short.

  The registry's own refusal is unchanged and is not redundant: link-time
  detection has holes (static libraries linked together need not report a
  duplicate), and an entry placed by hand rather than derived carries no symbol
  at all. The derive's rustdoc carries both messages and the two layers.

- (`nitinol-saga`): a structured `tracing` record at every point the saga
  writes a framework record of its own, carrying `event_type` (the canonical
  path the row was written under), `arm` (which arm of that declaration the
  record holds, from the family's own fixed set) and `stream_id`, plus the
  context of the write — a tell id, a timer, the sequence a dead letter
  occupies.

  The `event_type` column now names the declaration and nothing finer, so the
  arm a framework record holds is no longer legible from a stored row. Shipping
  the records in the same release as that change is what keeps arm-level
  visibility from having a gap: an operator reads `tell_requested` against
  `tell_failed`, or `scheduled` against `fired`, in the place they already
  watch. Each record is emitted after its append succeeds — one claiming a
  write that never happened would be worse than none.

  A user's own events are not reported. The framework reports what it wrote
  itself, so a deployment's records do not grow with every domain event a saga
  persists; arm-level measurement of a user's events is the user's to add.
  Nothing is added to the dependency tree: `tracing` was already a dependency
  of the crate.

- (`nitinol-conformance`): a conformance suite that makes the laws of the
  contract (L-1 to L-9) executable for *any* interpreter.
  `nitinol_conformance::verify(&my_interpretation).await` drives one clause per
  law and names the law it found broken. Until now those laws were prose in
  `nitinol-contract` plus one-off fixtures inside `nitinol-eventsource`'s own
  test files: anyone writing a second interpreter had nothing to check it
  against, and the laws could only be read, not run.

  The suite supplies the domain — a small `Ledger` with its commands, questions
  and facts — because a suite that let each interpreter bring its own decider
  would grade each one against a different domain. It also supplies the store
  and the stream key, and reads the resulting stream back and decodes it itself,
  so no clause depends on an interpreter agreeing with its own account of what
  it did. Wiring an interpreter up means implementing `Interpretation` and
  `Interpreter`: classify each raw outcome into `Interpreted` / `Unanswered`
  once at your own boundary, and give `quiesce` a real synchronisation point.
  The format needs no wiring at all — `LedgerEvent` names `LedgerCodec` as the
  codec that writes it, so an interpreter reaches the suite's bytes through the
  event type itself.

  The crate reaches no interpreter and no async runtime — neither
  `nitinol-eventsource`, `nitinol-runtime` nor `tokio` is in its dependency
  tree — so whichever runtime `verify` is awaited on is the caller's choice. It
  is a `dev-dependency` of `nitinol-eventsource`, whose aggregate activation now
  passes every clause as part of the ordinary test run, with no feature flag: a
  law that only held under an opt-in configuration would not be a law the crate
  keeps. A second integration test consumes one and the same `Decider`
  implementation through both that activation and an external executor built on
  no runtime at all, and requires the two to leave the domain unable to tell
  them apart — same verdicts, same answers, same facts under the same sequence
  numbers.

  Nothing in `nitinol-contract` changes: the suite is written against its
  existing public surface, and the laws' documentation gained only the name of
  the clause that fixes each one.

- (`nitinol-contract`, `nitinol`): a contract crate holding `Event`,
  `Aggregate` and `Snapshotable`, reachable as `nitinol = { features =
  ["contract"] }`. The three traits are pure — `apply` is a synchronous state
  transition, replay is deterministic, and none of them performs I/O — but they
  were defined in `nitinol-eventsource`, which requires Tokio. A domain-layer
  crate that keeps itself runtime-free therefore could not name the contract it
  is written against. It now can: `nitinol-contract` depends on no other
  nitinol crate — its only dependency is `bytes` — and `nitinol-persistence`
  depends on it rather than the other way round. Neither `tokio` nor
  `nitinol-runtime` appears in the `contract` feature's dependency tree.

  Nothing moves for existing users. `nitinol-eventsource` re-exports all three
  traits, so `nitinol::eventsource::{Event, Aggregate, Snapshotable}` and
  `nitinol_eventsource::{...}` keep resolving — to the *same* trait items as
  `nitinol::contract::{...}`, not to forwarding wrappers, so an aggregate
  written against either path satisfies the other's bounds and can be handed to
  `AggregateProps` unchanged.

  `#[derive(Event)]` comes with the feature and now generates
  `impl ::nitinol::contract::Event` instead of `::nitinol::eventsource::Event`.
  The derive previously forced anyone who used it to enable `eventsource`, and
  with it Tokio, purely to make the generated path resolve. Both paths name one
  trait, so derives on the `eventsource` feature are unaffected.

  Execution-side abstractions stay where they are: `Codec`, the aggregate
  activation and the projection layer describe how the runtime drives an
  aggregate, not what an aggregate is, and are not part of this crate.

- (`nitinol-contract`): `Decider<C>`, `Decision<E, O, R>` and `Query<M>` — a
  pure vocabulary for deciding a command and for asking state a question.
  `decide` is synchronous, takes `&self` and returns a value, so "a decision
  performs no I/O" is stated by the type rather than by a comment, and a domain
  crate can property-test its decisions with no async runtime in the dependency
  tree. `Query<M>` is the same for questions: it produces an answer, never an
  event.

  A decision states the facts and the answer together —
  `Decision::persist(events).output(answer)` — or refuses the command with
  `Decision::reject(rejection)`, which carries no events and no output. The
  builder is a typestate: `persist` yields an `Accepting`, and only `output`
  completes a `Decision`, so a decider that states facts but forgets to answer
  does not compile. A command that asks nothing says so once, as
  `type Output = ()`.

  The laws that make any two correct interpreters observationally equivalent
  (L-1 to L-9) are written out in the crate documentation, along with the
  extension rule they follow from: existing contracts are frozen, and new
  meaning arrives as a new trait.

  These are now the framework's only decision and query contracts:
  `nitinol-eventsource` interprets them directly and re-exports them, so
  `nitinol_eventsource::{Decider, Decision, Query}` resolve to the *same* trait
  items, not to forwarding wrappers. `nitinol::contract` re-exports `Decider`,
  `Decision`, `Accepting` and `Query` alongside `Event`/`Aggregate`/
  `Snapshotable`, for the same reason: a `contract`-only, Tokio-free domain
  crate can decide commands and answer queries through `nitinol::contract`
  alone, without enabling `eventsource`. See the Removed entry for the
  effectful `Decider` and `Effect` they replace.

- (`nitinol-eventsource`, `nitinol-saga`): a system-held default `EventStore`.
  `EventSourceSystemBuilder::with_event_store(store)` binds one store to the
  system, and every spawn entry point then resolves it instead of having each
  call site carry the `Arc`: `spawn_aggregate::<A>(id)` /
  `aggregate_props::<A>(id)` on the aggregate side, and — through the new
  `SagaDefaultStoreExt` — `spawn_saga(saga_id, producer)` for a saga's own
  journal, `system.subscription(&key)` for the upstream it polls, and
  `system.saga_manager_props(producer)` for a manager's journal, with each
  observed source bound on the returned builder via
  `.subscribed_to::<E>(system.subscription(&key))`. `EventStore` is
  stream-keyed (`append(key, ..)`,
  `LoadQuery::by_stream`), so one instance holds every aggregate's stream and
  every saga's journal side by side under their own keys, which is what makes a
  single default sufficient rather than a registry of named stores.

  Every default keeps a per-spawn override that takes precedence, so splitting
  streams across store instances stays expressible:
  `spawn_aggregate_with_store` / `aggregate_props_with_store`,
  `spawn_saga_with_store`, `Subscription::stream(&store, &key)` and
  `SagaManagerProps::new(store, producer)`.

  Whether a default exists is a typestate on the system
  (`EventSourceSystem<StoreUnset>` / `EventSourceSystem<StoreSet>`): the
  store-less forms exist only on a system that was given one, so relying on a
  store that was never configured is a compile error rather than a failure at
  the first spawn. The parameter
  defaults to `StoreUnset`, and a system built without `with_event_store` keeps
  exactly the previous surface — `spawn_aggregate(id, store)`,
  `aggregate_props(id, store)` and `SagaSystemExt::spawn_saga(saga_id, store,
  producer)` — so existing wiring compiles unchanged.

  Superseded before release: the store a system holds now comes from a
  persistence supplier, so `with_persistence` replaces `with_event_store` and
  the per-spawn overrides are gone. See the Changed and Removed entries for the
  supplier.

- (`nitinol-saga`): `SagaSystemExt` / `Subscription` — spawning a saga from an
  `EventSourceSystem`, symmetrically to `EventSourceSystem::spawn_aggregate`.
  An aggregate spawn already went through the system, while a saga spawn went
  straight to `ProcessSystem` and had the caller hand over a hand-built
  `SequenceCursor`.
  `system.spawn_saga(saga_id, producer).subscribed_to(subscription)` takes the
  `ProcessSystem` from the system instead, and the saga's journal comes from
  the system's persistence provider.
  `Subscription::stream(&store, &key)` folds the upstream store and its start
  position into one value and defaults to the beginning of the stream, so a
  saga catches up on what was written before it was spawned;
  `Subscription::with_after(n)` resumes past a position already processed.

  The trait is declared in `nitinol-saga` rather than as an inherent method on
  `EventSourceSystem`, because `nitinol-saga` depends on `nitinol-eventsource`
  and an inherent method would make that crate depend back on this one. The
  subscription requirement stays enforced at compile time: `spawn()` exists only
  after `subscribed_to()`.

  `SagaProps` remains the entry point for a saga that needs
  `with_enqueue_policy`, `with_dead_letter_subscriber` or
  `with_crash_restart_factory`. A saga's own timer wiring is resolved from its
  alphabet's `#[subscribe(deadline)]` declaration rather than a builder call,
  and a record whose upstream bytes fail to decode is reported through
  `tracing` and skipped rather than routed to a configurable handler.

- (`nitinol-saga`): `SagaManagerProps` / `SagaManagerProxy` — a saga instance
  manager. Previously one `SagaProps` spawn meant one saga bound to one fixed
  `SagaId`, so running a process-manager instance per correlation id required
  pre-spawning every id, and each instance ran its own `DirectPollerProcess`
  over the shared upstream stream — `M` upstream records across `N` instances
  cost `M × N` decodes. The manager holds one upstream subscription per
  declared source, shared by every instance of the saga type, and
  interprets `Saga::correlate` at runtime: an id with no resident instance is
  spawned as a child and replays its own stream before the event that caused
  the spawn is delivered; an id already resident is handed the event directly.
  `SagaManagerProps::with_instance_passivation(after)` stops an instance that
  has been idle for `after`, and a later event for the same id spawns it again
  with its state restored by replay. Every instance-level setting `SagaProps`
  accepts has a counterpart on the manager, which hands it to each instance it
  spawns: `with_enqueue_policy`, `with_dead_letter_subscriber` and
  `with_crash_restart_factory`. A saga's own timer wiring needs no counterpart
  here: the host resolves the resident timer core from the saga's alphabet, so
  a manager's instances get their deadlines on exactly the same terms a
  standalone saga does. Without the counterparts above a manager whose
  `Saga::correlate` is constant (the degenerate single-instance case below)
  would not reproduce what `SagaProps` gives a resident saga: the dead letters
  its instances write would have no subscriber, the configured DLQ filter
  would be ignored, and a tell left in flight across a passivation could not
  be reconstructed. A record no `Saga::correlate` claims has its source's
  shared cursor advanced past it rather than attributed to any instance.

  The manager process itself is spawned as persistent: idleness is a
  per-instance signal that `with_instance_passivation` acts on, whereas a
  system-wide default idle timeout reaching the manager — the sole owner of
  every source's subscription and the registry, with nothing left to revive
  it — would silently stop the whole fan-out during a quiet upstream.

  Collapsing each source's per-instance subscriptions into one moves that
  source's cursor decision to the manager: it withholds that source's cursor
  when the addressed instance could not settle a record (so the record is
  redelivered), and advances past a record that correlates to no instance, so
  one unclaimed record cannot starve every instance behind it. Each declared
  source keeps its own cursor, independent of every other source's, exactly as
  under a standalone saga. A record addressed to an instance whose stream
  already carries the durable `Ended` marker is recorded as
  `SagaFailure::EndedSagaReceivedMessage` on that instance's own stream and the
  cursor moves on.

  `SagaProps` remains the way to spawn a saga that owns its own subscriptions
  — one per declared source. A `Saga::correlate` that always answers the same
  `SagaId` reduces the manager to exactly one instance, which is the migration
  path from the resident single-saga wiring.

- (`nitinol-persistence`): `EventStore::append` states a fifth OCC clause,
  `OCC-5`: once a reader has observed `global_sequence = N`, no event carrying
  a `global_sequence` at or below `N` becomes newly visible afterwards. This is
  a new obligation on every backend, not a restatement of an existing one — a
  backend that assigns `global_sequence` outside the transaction that commits
  the event (a plain auto-increment column taken before commit is the usual
  way) can let a checkpoint-following reader pass an event that a slower,
  earlier-numbered writer has not committed yet, so the reader never sees it.
  Nothing about `OCC-1` through `OCC-4` catches this, because none of them puts
  a reader and a writer at the same table. `OCC-3`'s note that the
  concurrent-reader visibility clause is not fixed by a test is updated to
  point at the new suite that now fixes it. Per #74, the OCC clauses are part
  of `EventStore`'s documented rustdoc contract, so this addition follows
  semver: an out-of-tree backend that has not been run through the new
  conformance suite is not known to satisfy `OCC-5`, even though it compiles
  and satisfies `OCC-1` through `OCC-4` unchanged.

- (`nitinol-store-conformance`): a conformance suite that verifies any
  `EventStore` implementation against the full `OCC-1`–`OCC-5` contract — the
  store contract's counterpart to what `nitinol-conformance` is for the
  interpreter contract, and to what Akka/Pekko's persistence TCK is for a
  plugin author. `nitinol_store_conformance::verify(&store_under_test,
  &executor).await` runs `verify_deterministic`, which constructs each
  `OCC-1`–`OCC-4` situation itself and needs no executor, followed by
  `verify_under_concurrency`, which spawns concurrent writers through the
  caller-supplied `Executor` against a checkpoint-following reader and
  requires it to observe every committed event exactly once — the one clause
  that needs a reader and writers at the same time. A provider implements
  `StoreUnderTest::bring_up` to hand back an empty store and an `Executor` so
  the writers reach the backend independently of one another; a run whose
  writers queue behind one connection proves nothing about concurrency even if
  it passes.

  The crate depends on no async runtime — neither `tokio` nor
  `nitinol-eventsource` is in its dependency tree — so whichever runtime
  `verify` is awaited on is the caller's choice.

- (`nitinol-eventsource`): an activation whose append is refused because another
  writer has taken its sequence now emits one `tracing` event before it stops,
  under the target `nitinol_eventsource::occ` and the name
  `non_genesis_sequence_conflict`, carrying `aggregate_id` and the `sequence`
  the append was refused at. Losing that race is already handled — the
  activation stops and the reference above it resolves a fresh one — so the
  repair was invisible from the outside and its rate could not be measured,
  which is the measurement that decides whether restricting an aggregate to a
  single activation is worth its cost and whether an aggregate boundary is
  drawing too many writers. Those two values are fixed as part of the crate's
  API, because an operator's filter is written against them.

  Nothing else that ends an append emits it: a refusal on the genesis sequence
  is a creation command arriving twice and is still answered as
  `AskError::AlreadyCreated`, a store that failed to answer says nothing about
  who owns the stream, and a command the decider refused never reached the
  store. No conflict semantics, error type or retryability classification
  changed, and no dependency was added.

  What the event counts is the refusal, not its cause — a second activation of
  the same aggregate and an unrelated writer against the same store are
  indistinguishable here.

### Changed

- **BREAKING** (`nitinol-eventsource`): `system::SystemHandle` and
  `EventSourceSystem::erase_store` are removed. `EventSourceSystem::to_contingent`
  answers a `ContingentSystem` in their place. Where a `SystemHandle` was a
  typed system over an erased store, with every method the typed system has,
  a `ContingentSystem` is its own type and offers only what holds whatever the
  deployment's store: there is no `persistence()` to reach the store through and
  no `snapshot_persistor()`. The view is not memoised per typed system: each
  `to_contingent` builds one over the same node, so the registry and the
  snapshot persistor are still one.

  This supersedes what the entries below say about the erased handle holding
  the journal alone, and about `SagaDelivery::new` requiring
  `A::Recover: RecoverOn<A, Journal>`.

- **BREAKING** (`nitinol-saga`): `SagaComponents::system()` answers
  `&ContingentSystem` rather than `&SystemHandle`.

- **BREAKING** (`nitinol-saga`): `SagaDelivery::new::<A, C>` requires
  `A::Recover: RecoverOnContingent<A>`, which every aggregate meets, in place
  of `RecoverOn<A, Journal>`. A delivery may be addressed to a `Recover = Latest`
  aggregate.

- (`nitinol-contract`, `nitinol-persistence`, `nitinol-macros`, `nitinol`): the
  event identity contract — `EventType`, `Family`, `TypeName`,
  `ParsedEventType`, `MaterializedPath`, `MaterializedPathParseError`,
  `EventRegistryEntry`, `RESERVED_NAMESPACE` and
  `is_within_reserved_namespace` — is defined in `nitinol-contract`. It is what
  a domain promises the machinery about the names its events are written down
  under, so it belongs with the contract rather than with the machinery that
  receives it. `nitinol-persistence` now depends on `nitinol-contract` and
  re-exports every one of these items from its root (and the reserved-namespace
  rule from `reserved`), because an event type is part of the shape of a stored
  row; `nitinol_persistence::EventType` and `nitinol_contract::EventType` are
  the same type, and code importing the persistence paths compiles unchanged.
  What gathers and restores declarations — `EVENT_REGISTRY`, `EventRegistry`,
  the uniqueness symbol and `reject_reserved_id` — stays in
  `nitinol-persistence`, and `EVENT_REGISTRY` holds the contract's
  `EventRegistryEntry`, which gains `declared_by()` and `event_types()` so the
  machinery can read what an entry was built with.

  The contract documents the identity as laws `ID-1` to `ID-4`, beside `L-1` to
  `L-9`: one declaration, one canonical path that reads back one way; one
  encoding both sides of the column agree on; one declaration per path; and the
  `nitinol` namespace reserved for the framework, with its family-side
  enforcement point in the contract and its stream-key one in
  `nitinol-persistence`. They are fixed by compile-time refusals and the
  contract's own tests rather than by a conformance suite.

  `nitinol::contract` names the identity types too, so a `contract`-only build
  reaches them without going through `nitinol::persistence`.
  `#[derive(Event)]` generates `::nitinol::contract::{EventType, Family,
  TypeName, EventRegistryEntry}` in place of the `::nitinol::persistence` paths
  and still places its entry in `::nitinol::persistence::EVENT_REGISTRY`; code
  that derives `Event` is unchanged.

- (`nitinol-persistence`): `CustomStore`'s `Store`, `ProjectionOffsetSlot` and
  `SagaOffsetSlot` implementations bound the snapshot parameter by a sealed
  trait that `Unprovided` and `Album` implement, which are the only two states
  the builder produces, so `Store::snapshot_slot` answers from one
  implementation.

- (examples): `examples/eventsource/4.snapshot` saves its snapshot with
  `proxy.snapshot()` instead of building a `PersistedSnapshot` — payload,
  sequence and timestamp — by hand.

- (nitinol-sqlx): a load builds its statement out of the conditions its query
  holds, one statement per shape of query, so the plan Postgres keeps for it
  no longer depends on the size of the journal; recovering from a snapshot
  over a 22 202-row journal no longer walks every row (see `BENCHMARKS.md`).
  What a load serves is unchanged.

- (nitinol-eventsource): a projector saves its offset — and under
  `ExactlyOnce` with a `TxProvider` begins and commits its transaction — once
  per batch rather than once per event. A batch is what one read of the
  journal returned, at most `with_batch_limit` records; while a projector is
  caught up it is often one record. On Postgres a 1000-record `ExactlyOnce`
  catch-up pays one commit where it paid a thousand (see `BENCHMARKS.md`). Each
  delivery mode reads the same as before with "the batch" for "the event":
  - `ExactlyOnce` with a `TxProvider`: one `begin`, every handler of the batch
    inside that one transaction, the offset saved at the batch's end inside it,
    one `commit`. A failure at `begin`, in any handler, at the save or at the
    commit rolls the transaction back (a failed commit is still read as
    uncommitted) and redelivers the whole batch from its first record; the
    records after the failing one are not projected.
  - `ExactlyOnce` without a `TxProvider`: still no framework save. The records
    before a failing handler are settled, and redelivery starts at the failing
    one.
  - `AtLeastOnce`: the handlers run in order and the offset is saved once, at
    the last record that settled. A failing handler stops the batch there and
    is redelivered with everything behind it; a failed save redelivers the
    whole batch.
  - `AtMostOnce`: the batch's end is saved once before any handler runs, and a
    failing handler is still left behind while the rest of the batch is
    applied.
  - Records skipped as already applied or of an unfollowed type count as
    settled, and a batch of nothing else saves nothing and opens no
    transaction. `ProjectionContext::current_sequence` is still the record's
    own sequence.

  What changes for a read model is the size of the unit that is redone: a
  restart, a rollback or an unknown commit outcome redelivers the batch rather
  than one event, so an `AtLeastOnce` handler is handed more records again
  after a crash, and an `ExactlyOnce` transaction holds up to a batch of
  writes. `ProjectorProcess` now receives the batch its poller reads instead of
  one `LoadedEvent` at a time (`Receive<PolledBatch<LoadedEvent>>`, answering
  how far it settled). It is not a message a user sends, so this is not a
  breaking change. `DurableSubscription::spawn_child` and
  `DurableStreamProxy::subscribe_from` still deliver one record per `ask`.

- (nitinol-eventsource, nitinol-saga): every poll-driven consumer — a
  `DurableStream`, a `DurableSubscription` and so a projector, and a saga's
  observed sources, delivery host and deadline index — now makes its first
  read as soon as it is spawned rather than an interval later. The interval
  between consecutive reads and the delivery host's backoff after a hold are
  unchanged, and so are where a consumer resumes from and what it delivers.
  What an existing deployment sees is the first read arriving up to one
  interval earlier; nothing breaks. A projector started over a stream already
  written no longer waits out 250 ms before catching up. A `DurableStream`'s
  shared poller still reads nothing until the stream is subscribed to, so its
  first real read comes on the first turn after `subscribe`. A poller or
  partition restarted by supervision keeps the driver that times it, and waits
  one interval before reading again.

- **BREAKING** (`nitinol-saga`): a restarted saga manager no longer reads its
  upstream sources again from the position each `Subscription` names. Every
  declared source is read by one child process of the manager per partition,
  and each records how far it has settled in the system's saga-offset slot —
  the slot the delivery host records in — so a restart resumes each source
  from that offset. The cost of a restart no longer grows with the length of
  the upstream history.

  - Where a partition resumes is the higher of the `Subscription`'s floor
    (`with_after`, still a floor: nothing at or below it is ever delivered)
    and its recorded offset. The offset counts in the dimension the
    subscription reads in — a stream's own sequence for
    `Subscription::stream`, the store's global sequence for
    `Subscription::global`.
  - New keys are written to `saga_offsets`:
    `nitinol.saga-manager.{n}:{host}:{source}.{partition}`, where `host` is
    the delivery host's identifier (`with_delivery_id`, or the path of the
    saga's own event type by default), `n` is its byte length and `source` is
    the path of the declared source's event type. The part differs from the
    delivery host's `saga-delivery`, so the two share one table.
  - The partition count is `with_partitions` (one by default), shared with
    the delivery host and the deadline index, and a record goes to the
    partition `partition_of` puts its instance's id in. Changing the count is
    done the delivery host's way: drain every partition, stop, start with the
    new count.
  - The offset moves only as far as every record below it is settled, at most
    once per poll. A record whose decision the store refused (the saga stays
    alive) stops the partition at it: nothing past it is read, the same record
    is handed again on the next poll, and a restart brings it to `handle`
    again from the offset below it — the recovery a re-read from the
    subscription's position used to provide. An offset that fails to save is
    reported and offered again on the next poll.
  - The consumed position on a saga's own stream only drops duplicates: an
    offset lost, lowered or reassigned costs a re-read and never a second
    decision. An instance with a pending deadline and nothing new upstream is
    brought back by the deadline index, not by a re-read.
  - Reported through `tracing` as `saga manager partition resumed` (source,
    partition, resume position, floor, recorded offset),
    `saga manager partition is held at an unsettled record`, and
    `saga manager could not record its progress; retrying on the next tick`.

  `nitinol-eventsource` now exports `DEFAULT_POLL_INTERVAL`, the cadence a
  saga source that names no `with_poll_interval` is polled at.

- **BREAKING** (`nitinol-contract`, `nitinol-eventsource`, `nitinol-saga`,
  `nitinol`): every spawn is on an `EventSourceSystem`, and takes every store it
  needs from it. No public API names a store, a supplier or a persistor by hand.

  There are two ways to start anything and no more: **props-first**,
  `XProps::new(..)…spawn(&system)`, and **system-first**,
  `system.x_props(..)…spawn()`. Both meet on one private path per props, so they
  reach the same registry, the same journal and the same activation — which form
  a deployment writes is a matter of where the wiring reads better and nothing
  else. `system.spawn_aggregate` and `system.aggregate_proxy` are shorthands for
  the system-first form rather than a third way.

  What a props carried before was a destination a caller had taken out of a
  supplier and handed back in. That made half of the framework's wiring
  resolve the one store its system distributes and the other half name a store
  of its own, and it let a deployment half-move a stream: two activations
  writing to two worlds, with nothing in the types saying so. Reaching a second
  destination is now a second supplier and a second system over it, which is
  what reaching two destinations has to be.

  | was | is |
  |---|---|
  | `AggregateProps::<A>::new(id, store)` | `AggregateProps::<A>::new(id)` |
  | `AggregateProps…spawn(&process_system)` | `AggregateProps…spawn(&system)` |
  | `ProjectorProps::new(id, &persistence, producer)` | `ProjectorProps::new(id, producer)` |
  | `ProjectorProps…spawn(&process_system)` | `ProjectorProps…spawn(&system)` |
  | `ProjectorProps<P, Cs, Tx, E, O, H>` | `ProjectorProps<P, Tx, E, O, H>` — the offset store is the system's |
  | `with_tx_provider` required `Cs: OffsetStore<Tx = TP::Tx>` | the match is `St::ProjectionOffsets: OffsetStore<Tx = Tx>` at the `spawn`, where both are known |
  | `DurableStream::new(topic, store, transform)` | `DurableStream::new(topic, transform)` |
  | `DurableStream…spawn(&process_system)` | `DurableStream…spawn(&system)`, or `system.durable_stream(topic, transform)…spawn()` |
  | `DurableSubscription::new(store, transform)` | `DurableSubscription::new(transform)`; the journal is an argument of `spawn_child` / `spawn_child_for` / `spawn_from` |
  | `SagaManagerProps::<S>::new(store, producer)` | `SagaManagerProps::<S>::new(producer)` |
  | `SagaManagerProps…spawn(&process_system) -> SagaManagerProxy<S>` | `SagaManagerProps…spawn(&system) -> SagaHostProxy<S>`, requiring `St: SagaOffsetSlot` — it starts the manager *and* the delivery host, as the system-first form already did |
  | `Subscription::stream(store, &key)` | `Subscription::stream(&key)` |
  | `Subscription::global(store)` | `Subscription::global()` |
  | `Hosted` | `Hosted<St>`, carrying the typed `EventSourceSystem<St>`; `Hosted::new` takes it |
  | `SagaHosted<S, Cs>` | `SagaHosted<S, St>` |
  | `SagaSystemExt::SagaOffsets` | `SagaSystemExt::Store: SagaOffsetSlot` |
  | `SagaComponents::system() -> Option<&SystemHandle>` | `-> &SystemHandle` |
  | `SnapshotPersistor::spawn(&ps, &persistence)` | `system.snapshot_persistor().await` — one process per system |

  Carrying the typed store into `Hosted<St>` rather than erasing it is what
  keeps the two forms observationally identical: a slot the deployment's store
  does not hold is the same trait-bound error at a system-first `spawn()` as at
  a props-first `spawn(&system)`. A system-first form over an erased handle
  would have moved that check to run time.

  Migrating: build a system where a test or a wiring held a `ProcessSystem` and
  a store —
  `EventSourceSystem::builder(ps).with_persistence(PersistenceProvider::new(store)).build()`
  — then drop the store argument from every constructor and spawn on the system.
  `system.process_system()` hands the `ProcessSystem` back for the entries that
  still take one (`DurableStreamProxy::subscribe_from` / `unsubscribe`, which
  look a poller up by name rather than resolve a store). Wiring that needed
  *two* activations of one stream — an optimistic-concurrency test — builds two
  systems over the same store, which is what two writers of one stream now is.

- **BREAKING** (`nitinol-contract`, `nitinol-eventsource`, `nitinol`):
  `Aggregate` has a required associated type `Recover`, and whether an
  activation starts from a snapshot is the aggregate type's own statement.

  `type Recover: Recovery<Self>` names one of two markers. `Never` replays the
  whole stream and asks its system for nothing but the journal, so it spawns on
  any store. `Latest` recovers from the newest snapshot the system's persistor
  holds and then replays only what was written after it; it is implemented only
  where `Self: Snapshotable`, and spawning such an aggregate requires the store
  to hold a snapshot slot. Both are exported from `nitinol_contract`,
  `nitinol_eventsource`, `nitinol::contract` and `nitinol::eventsource`, and
  `Recovery::POLICY` is a `RecoverPolicy` value for wiring that wants to report
  the choice — the choice itself is the type, because only a type can change a
  bound.

  The declaration is on the aggregate because whether a snapshot exists to
  recover from is a property of the type: the same type names the snapshot value
  and the codec that writes it. Saying it again at the wiring would leave two
  places to disagree, and saying it with a value would leave the mismatch
  between a recovering aggregate and a store with no snapshots to show up as a
  failure at the first load rather than as a compile error.

  There is no default: `Aggregate` implementors add one line.

  | was | is |
  |---|---|
  | `impl Aggregate for A { type Event = E; .. }` | `impl Aggregate for A { type Event = E; type Recover = Never; .. }` |
  | a snapshotting aggregate + `props.with_snapshot_persistor(p)` | `type Recover = Latest;` and nothing at the wiring |
  | `Snapshotable::restore(snapshot)` | `Snapshotable::recover(snapshot)` |

  A consequence worth stating: `SagaDelivery::new::<A, C>` now requires
  `A::Recover: RecoverOn<A, Journal>`. A saga's mapping is written once and
  names one system type for every deployment, so a host addresses its targets
  through the handle a system's store type is erased to — and only the journal
  survives that erasure. A `Latest` aggregate cannot be a delivery target; it is
  resolved through the typed system it was built on. (Since lifted: the host
  reaches its targets through a `ContingentSystem`, which carries the snapshot
  slot as a value, and `SagaDelivery::new` takes `RecoverOnContingent<A>`; see
  the `SystemHandle` entry under Changed and the delivery entry under Fixed.)

  The vocabulary follows the mechanism: an event is **replayed**, a snapshot is
  **recovered**. `restore` is not used for either.

- **BREAKING** (`nitinol-saga`): `host::<S>` starts the delivery host too, and
  requires a provider that supplies the saga-offset slot it records in.

  A manager journals what it decided and nothing more: the commands a decision
  implies reach their targets only because a delivery host reads that journal.
  Declaring the two separately meant a saga took two declarations, and a wiring
  that wrote the first and forgot the second ran, looked alive, and did nothing
  — which neither the type system nor the runtime could report. There is no
  wiring in which a hosted saga wants no delivery, so the host is not opt-in on
  the builder either: it is what hosting a saga is.

  Requiring the slot follows from that. A store with no saga slot is a store a
  delivery host cannot record progress in, so a saga cannot be hosted on it, and
  the refusal is at the wiring rather than at the host's first save — the same
  way `EventSourceSystem::projector_props` refuses a provider with no projection
  slot. Keeping the progress somewhere a restart cannot find it would weaken
  at-least-once without saying so, so it is not offered.

  | was | is |
  |---|---|
  | `system.deliver::<S>().with_poll_interval(d).spawn()` | `system.host::<S>(f)…with_delivery_poll_interval(d).spawn()` |
  | `system.deliver::<S>().with_delivery_id(id).spawn()` | `system.host::<S>(f)…with_delivery_id(id).spawn()` |
  | `system.deliver::<S>().with_partitions(n).spawn()` | `system.host::<S>(f)…with_partitions(n).spawn()` |
  | `host(..)…spawn()` answers `SagaManagerProxy<S>` | answers `SagaHostProxy<S>`; `pid` and `stop` are `.manager()`'s |
  | `host(..)` has type `SagaManagerProps<S, SourceBindings<S>, Hosted>` | `SagaManagerProps<S, SourceBindings<S>, SagaHosted<S, St>>` |
  | `impl<St: Store> SagaSystemExt for EventSourceSystem<St>` | `impl<St: SagaOffsetSlot> …` — a journal-only store has no `host` |

  Migrating: delete the `deliver` declaration and move its settings onto the
  `host` chain, renaming `with_poll_interval` to `with_delivery_poll_interval`
  there; reach the manager's `pid`/`stop` through `.manager()` and the
  operator entries through `.delivery()`; and name a saga-offset store on the
  provider — `CustomStore::builder().eventstore(..).saga_offsets(..)`, or
  `InMemoryStore`, which supplies every slot.

  The props-first form starts both halves on the same terms:
  `SagaManagerProps::<S>::new(f)…spawn(&system)` requires the same slot and
  answers the same `SagaHostProxy<S>`. There is no public way to start a
  delivery host alone, and a second host beside a running one is a second
  system over the supplier that holds its stores.

- **BREAKING** (`nitinol-persistence`, `nitinol-eventsource`, `nitinol-saga`,
  `nitinol-store-conformance`, `nitinol-conformance`, `nitinol-sqlx`,
  `nitinol`): a store is distributed by its backend's own `Clone`, and no part
  of the framework wraps a store handle in an `Arc`.

  The contract already said where identity comes from: cloning the store that
  was registered first must not lose the data region it names (`PRV-1`), and a
  shared pointer or a shared connection is neither necessary nor sufficient for
  that (`PRV-2`). The implementation said something else. A supplier boxed every
  slot it handed out into an `Arc`, every part's constructor asked for
  `Arc<dyn EventStore>`, and a caller holding an `InMemoryEventStore` — itself a
  handle over an `Arc<Mutex<_>>` — wrapped it again to be allowed to name it. A
  second layer that proves the property the first one already owes is withdrawn
  rather than deprecated: no alias and no hidden shim answers for an old shape,
  so a reference to one is a compile error.

  | was | is |
  |---|---|
  | `Arc<dyn EventStore>` | `store::Journal` |
  | `Arc<dyn SnapshotStore>` | `store::Album` |
  | `Store::Events` (associated type) | gone; `Store::events` answers with `Journal` |
  | `SnapshotSlot::Snapshots` (associated type) | gone; `SnapshotSlot::snapshots` answers with `Album` |
  | `PersistenceProvider::event_store` → `Arc<dyn EventStore>` | → `Journal` |
  | `PersistenceProvider::snapshot_store` → `Arc<dyn SnapshotStore>` | → `Album` |
  | `PersistenceProvider::projection_offsets` → `Arc<S::ProjectionOffsets>` | → `S::ProjectionOffsets` |
  | `PersistenceProvider::saga_offsets` → `Arc<S::SagaOffsets>` | → `S::SagaOffsets` |
  | `provider::CustomStore<E, S, P, Sg>` | `provider::CustomStore<S, P, Sg>` |
  | `CustomStoreBuilder::eventstore<E: EventStore + Clone + 'static>` | `<E: EventStore + 'static>` |
  | `CustomStoreBuilder::snapshot<S: SnapshotStore + Clone + 'static>` | `<S: SnapshotStore + 'static>` |
  | `AggregateProps::new(id, Arc<dyn EventStore>)` | `(id, impl Into<Journal>)` |
  | `SagaManagerProps::new(Arc<dyn EventStore>, producer)` | `(impl Into<Journal>, producer)` |
  | `Subscription::stream(Arc<dyn EventStore>, key)` | `(impl Into<Journal>, key)` |
  | `Subscription::global(Arc<dyn EventStore>)` | `(impl Into<Journal>)` |
  | `DurableStream::new(topic, Arc<dyn EventStore>, transform)` | `(topic, impl Into<Journal>, transform)` |
  | `DurableSubscription::new(Arc<dyn EventStore>, transform)` | `(impl Into<Journal>, transform)` |
  | `system::SystemHandle = EventSourceSystem<DynStore>` | `EventSourceSystem<Journal>` |
  | `SagaDeliveryExt::SagaOffsets: OffsetStore + 'static` | `: OffsetStore + Clone + 'static` |
  | `StoreUnderTest::bring_up` → `Arc<dyn EventStore>` | → `Journal` |
  | `SnapshotStoreUnderTest::bring_up` → `Arc<dyn SnapshotStore>` | → `Album` |
  | `OffsetStoreUnderTest::bring_up` → `Arc<Self::Store>` | → `Self::Store`, with `Store: OffsetStore + Clone + 'static` |
  | `Interpretation::interpret(ledger, Arc<dyn EventStore>)` | `(ledger, Journal)` |

  **A backend author derives `Clone` and writes nothing else.** `EventStore` and
  `SnapshotStore` now have the clone supertraits listed under *Added*, which is
  what the erasure calls. The requirement is the one `PRV-1` already stated — a
  clone of the registered store reaches the records the original does — so a
  backend whose handle was already cloneable, which is every backend here and
  the shape a connection pool takes, has nothing to change. One whose `Clone`
  would construct fresh state fails the conformance clause it always failed.

  **A wiring point passes the handle it holds.**
  `CustomStore::builder().eventstore(InMemoryEventStore::default())` is the
  whole of naming a journal, and the six entry points above take
  `impl Into<Journal>`, so a backend handle, a `Journal` and a `&Journal` are
  all accepted and all reach the one set of records. Where the framework needs
  a handle of its own — one per spawned process, one per poller, one per
  delivery partition — it calls `Journal::clone`, which is the backend's clone
  one level down.

  **The offset slots keep their associated types.** `OffsetStore::Tx` is an
  associated type of its own, so erasing an offset store would take a backend's
  transaction type out of sight. `ProjectionOffsetSlot::ProjectionOffsets` and
  `SagaOffsetSlot::SagaOffsets` are unchanged; what changed is that the supplier
  answers with them by value, and that the parts holding one
  (`ProjectorProps`, `SagaDeliveryProps` and the processes they start) hold the
  backend's handle rather than a shared wrapper around it.

- **BREAKING** (`nitinol-persistence`, `nitinol-eventsource`, `nitinol-saga`,
  `nitinol-store-conformance`, `nitinol-sqlx`, `nitinol`): the store that keeps
  an event consumer's progress is named for what it holds — an **offset** — and
  its key is a concrete type rather than a trait.

  What the store holds is a position in an order, which is what `offset` means
  in this field. In event sourcing `checkpoint` is also the word for a saved
  state, so a reader who took it that way would look for a snapshot. Nothing is
  deprecated and no hidden compatible shim answers for an old name: a reference
  to one is a compile error.

  | was | is |
  |---|---|
  | `store::CheckpointStore` | `store::OffsetStore` |
  | `store::CheckpointScope` (trait) | `store::OffsetScope` (struct) |
  | `CheckpointScope::checkpoint_key` | `OffsetScope::as_str` |
  | `error::CheckpointError` | `error::OffsetError` |
  | `store::InMemoryCheckpointStore` | `store::InMemoryOffsetStore` |
  | `store::checkpoint_store` (module) | `store::offset_store` |
  | `provider::ProjectionCheckpointSlot` | `provider::ProjectionOffsetSlot` |
  | `ProjectionCheckpointSlot::ProjectionCheckpoints` | `ProjectionOffsetSlot::ProjectionOffsets` |
  | `ProjectionCheckpointSlot::projection_checkpoints` | `ProjectionOffsetSlot::projection_offsets` |
  | `provider::DeliveryCheckpointSlot` | `provider::SagaOffsetSlot` |
  | `DeliveryCheckpointSlot::DeliveryCheckpoints` | `SagaOffsetSlot::SagaOffsets` |
  | `DeliveryCheckpointSlot::delivery_checkpoints` | `SagaOffsetSlot::saga_offsets` |
  | `PersistenceProvider::projection_checkpoints` | `PersistenceProvider::projection_offsets` |
  | `PersistenceProvider::delivery_checkpoints` | `PersistenceProvider::saga_offsets` |
  | `CustomStoreBuilder::projection_checkpoints` | `CustomStoreBuilder::projection_offsets` |
  | `CustomStoreBuilder::delivery_checkpoints` | `CustomStoreBuilder::saga_offsets` |
  | `CustomStoreBuilder::checkpoints` | `CustomStoreBuilder::offsets` |
  | `SagaDeliveryExt::DeliveryCheckpoints` | `SagaDeliveryExt::SagaOffsets` |
  | `SagaDeliveryProxy::advance_checkpoint` | `SagaDeliveryProxy::advance_offset` |
  | `nitinol_persistence::ProjectionId` | `nitinol_eventsource::ProjectionId` |
  | `nitinol_sqlx::PostgresCheckpointStore` | `nitinol_sqlx::PostgresOffsetStore` |
  | `nitinol_sqlx::CheckpointConflict` | `nitinol_sqlx::OffsetConflict` |
  | clauses `CKP-1` … `CKP-6` | `OFS-1` … `OFS-6` |
  | conformance `checkpoint` module | `offset` |
  | `checkpoint::CheckpointStoreUnderTest` | `offset::OffsetStoreUnderTest` |
  | `provider::verify_projection_checkpoints` | `provider::verify_projection_offsets` |
  | `provider::verify_delivery_checkpoints` | `provider::verify_saga_offsets` |
  | `provider::verify_checkpoint_independence` | `provider::verify_offset_independence` |
  | table `nitinol_checkpoint (projection_id, sequence)` | `nitinol_offset (scope, sequence)` |

  **The key is a concrete type.** `OffsetScope` owns the rendered key string and
  derives `Debug` / `Clone` / `PartialEq` / `Eq` / `Hash`; `load` and `save`
  take `&OffsetScope` rather than `&dyn CheckpointScope`. There are two ways to
  one and no third: `OffsetScope::new(name)` is what a deployment names itself —
  refused if the name is inside the reserved namespace, rendered verbatim
  otherwise — and `OffsetScope::framework_owned(part, name, partition)` is what a
  part of the framework names for one partition of one of its own consumers,
  rendered inside the reserved namespace. That the two cannot collide, and that
  the three elements render one key injectively whatever the name contains, is
  argued once on `OffsetScope` and is what `OFS-5` now names as its obligation —
  previously spread across each identifier type's own documentation. Consumers
  build their scope once, when they start, and hold it; there is no
  `AsRef<OffsetScope>`.

  **`ProjectionId` moved.** It is `nitinol_eventsource::ProjectionId` and
  `nitinol_eventsource::projection::ProjectionId`, beside the projector it
  names, and is reached through `nitinol::eventsource::ProjectionId` from the
  umbrella crate. It was in `nitinol-persistence` only because the offset
  store's key type had to be. It still refuses the reserved namespace, through
  `nitinol_persistence::reject_reserved_id` as `SagaId` does, and
  `impl From<&ProjectionId> for OffsetScope` is the user-named constructor —
  so a projection's key is still its identifier verbatim and every row written
  under the old vocabulary is found under the same text.

  **The two provider slots are a deployment choice, not a kind of consumer.**
  `PRV-4` is restated on that axis: a projection's offset belongs beside the
  read model it is building, which is the database an operator chose for *their*
  read side, and the offsets of the framework's own attachments belong beside
  the journal. `SagaOffsetSlot` is therefore the slot for **every** saga
  attachment — the delivery host now, the manager and the deadline index as they
  are written — rather than the delivery host's alone.

  **`OFS-4` no longer describes its consumers.** A save that is not a move
  forward is still the backend's to answer, refusing and taking both conforming,
  and the suite still never makes one. What the clause now says such a save
  *means* stops at "more than one writer holds that key": the steps each
  consumer takes before and after are the consumer's. More than one writer is
  something a clustered deployment reaches temporarily while the nodes' views of
  the membership disagree, and it is a liveness event — more redelivery — rather
  than corruption. Paired with it is the consumer's own obligation, stated for
  the first time: **a refused save does not stop a consumer; it carries on and
  saves again the next time it moves forward.** `nitinol-sqlx`'s `OffsetConflict`
  is documented in the same terms.

  **A `nitinol_checkpoint` table written before this change cannot be read.**
  No migration tool is provided and `0002` is rewritten rather than altered.
  Drop the old table, create the new one by migrating, and let each consumer
  resume from the position it is configured with.

- **BREAKING** (`nitinol-saga`, `nitinol`): the workspace is **0.5.0**, and a
  saga stream written by 0.4 or earlier cannot be read by it.

  A saga's own stream now holds four kinds of row and no more: a domain event —
  the catch-all — plus the three facts the framework declares for itself,
  `nitinol.saga.schedule`, `nitinol.saga.consumed` and
  `nitinol.saga.lifecycle`. A row inside the reserved namespace matching none of
  those three is a corrupted stream or a version mismatch, and `SagaPersisted`
  refuses it: the load fails rather than reading past it. So every 0.4 stream
  carrying an outbox marker, a dead letter, a disposition marker, or a position
  under the old `nitinol.saga.consumed_position` name is unreadable, and so is
  one carrying only the `Ended` arm of the outbox envelope.

  That refusal is deliberate and there is no way round it. "Recognise it and
  skip it" would mean keeping a reader for a mechanism that no longer exists,
  and a withdrawn record's bytes may well decode cleanly as a domain event — so
  reading past one would quietly fold a bygone mechanism's bookkeeping into the
  saga's state. No migration tool, no skip switch and no quiescing procedure is
  provided; development and test stores are wiped.

- **BREAKING** (`nitinol-saga`): a saga terminates, consumes and refuses
  through the three facts above.

  `Ended` has a declaration of its own, `nitinol.saga.lifecycle`, instead of
  sharing an envelope with a transport mechanism's transitions: "this saga
  terminated" is a fact about the saga's own life, and reading it no longer
  requires knowing that mechanism's grammar. The consumed position is
  `nitinol.saga.consumed`, naming both the upstream stream it was read from and
  the declared source it settled.

  An input `Saga::handle` answers `Err` is now settled by a **position-only
  append** — it was seen, it produced nothing, and that one row is all it
  leaves — with the error itself reaching an operator through `tracing::error!`.
  A record routed to a saga that has already terminated, a deadline firing that
  cannot be read back, and a firing `handle` refuses are each reported and
  dropped with nothing durable written: a terminated saga records no further
  facts, and a firing carries no position to settle.

- **BREAKING** (`nitinol-saga`): replay is a fold and nothing else.

  `process::replay` restores the saga's state and its consumed positions and
  reports the schedules still pending; it decides nothing and writes nothing.
  The branches that decided a pending tell's fate — re-dispatch from a durable
  marker, appending a synthetic `TellFailed`, writing a dead letter mid-replay —
  are gone with the mechanism they served. What a restart still does is
  idempotent reconnection: re-subscribe each declared source from the position
  the journal records for it, and re-arm every unfired deadline.

- (`nitinol-saga`, `nitinol-eventsource`): the delivery guarantee is written
  down on `SagaDeliveryProps` rather than on the withdrawn `SagaEffect::tell`.

  It states where at-least-once comes from — the host's checkpoint moves only
  after every delivery a record implied has landed, and that window is the whole
  of it — what a held partition means and what it costs, and the two layers a
  failure belongs to: transport is the host's to retry, hold and report, while a
  business failure reaches the saga the only way a domain fact can, as an input
  (the answer the addressed aggregate recorded, or the saga's own deadline
  firing when none came). `nitinol-eventsource`'s `R-2` resolve clause links
  there instead of restating a per-stage contract.

- **BREAKING** (`nitinol-eventsource`, `nitinol-saga`): every wiring point
  resolves its stores from a supplier instead of being handed each store at the
  call.

  `EventSourceSystem::builder(ps).with_persistence(PersistenceProvider::new(store)).build()`
  is how a system is built, and `build` exists only once a supplier has been
  supplied, so there is no system whose stores nobody named. The store is the
  system's type parameter, which is what decides the entry points it has:
  `spawn_aggregate(id)` / `aggregate_props(id)` / `aggregate_proxy(id)` need
  only the journal, `snapshot_persistor()` needs the snapshot slot, and
  `projector_props(projection_id, producer)` needs the projection-checkpoint
  slot. A slot the store does not hold is a compile error at the wiring that
  needs it rather than a failure at the first save.
  `system.snapshot_persistor()` hands out **one** persistor process per system,
  shared across clones, because the snapshot contract is written for a single
  consumer serialising its calls; `SnapshotPersistorProxy::pid` is how two
  handles are told to be that one process.

  `SnapshotPersistor::spawn(&ps, &persistence)`,
  `ProjectorProps::new(projection_id, &persistence, producer)` and
  `SagaDeliveryProps::new(&persistence)` take the supplier rather than the
  stores, each resolving the slots it needs — a projector the journal together
  with the projection slot, a delivery host the journal together with the
  delivery slot — so the two halves of a wiring cannot come from two worlds.
  `SagaSystemExt` is now one trait over any store, with
  `spawn_saga(saga_id, producer)`, `subscription(key)` and
  `saga_manager_props(producer)` journalling onto the supplier's store, and
  `SagaDeliveryExt::saga_delivery_props::<S>()` is the delivery host's entry
  point, separate because the delivery slot is one a store need not hold.

  Props taken from a system now carry where they start, so
  `.spawn().await` completes the wiring: `aggregate_props`, `projector_props`,
  `spawn_saga`, `saga_manager_props` and `saga_delivery_props` all hand back
  props in a `Hosted` state whose `spawn` takes no argument. Props built
  directly are `Unhosted` and keep the argument they always took —
  `AggregateProps::new(..).spawn(&ps)`, `SagaProps::new(..).spawn(&ps)`,
  `SagaManagerProps::new(..).spawn(&ps)`,
  `ProjectorProps::new(..).spawn(&ps)` and
  `SagaDeliveryProps::new(..).spawn(&system)` — which replaces the call that
  took a `ProcessSystem` and ignored it. `system::SystemHandle` is the system
  with the store's type erased, and `EventSourceSystem::erase_store` is how a
  caller gets one; only the journal survives the erasure, so a slot nobody
  supplied stays unreachable through it. (Both are since replaced by
  `ContingentSystem` and `EventSourceSystem::to_contingent`, through which the
  snapshot slot survives as a value; see the `SystemHandle` entry under
  Changed.)

  `SagaComponents::system` hands a saga the system hosting it — the same
  process system, the same aggregate registry and the same supplier — so a
  producer that needs a reference to tell resolves it there rather than from a
  clone of the system captured outside the spawn. It answers `Some` for every
  incarnation a system's own entry point started and `None` for one built from
  props on a store, which is the path that has no system to name.

  The low-level entry points that name a store are unchanged and are how a
  second destination is reached: `AggregateProps::new`, `SagaProps::new`,
  `SagaManagerProps::new`, `Subscription::stream` / `Subscription::global` and
  `DeadLetterQueue::new`. Reaching two destinations is therefore something an
  operator writes down — a second supplier, assembled and named as such —
  rather than a per-spawn argument at one call among many.

- **BREAKING** (`nitinol-persistence`): `CheckpointStore::load` and
  `CheckpointStore::save` take `&dyn CheckpointScope` instead of
  `&ProjectionId`. A checkpoint store is the progress cache every event
  consumer shares, and more than one kind of consumer now files progress in it.
  `ProjectionId` implements `CheckpointScope` and renders **verbatim**, so
  stored rows keep the keys they were written under and existing projection
  behaviour is unchanged; `&ProjectionId` still coerces at the call site, so
  callers pass what they already passed. Framework-owned consumers render
  inside the reserved namespace, which every user-facing identifier constructor
  refuses — so the two key spaces cannot collide and the provider's one table
  is shared rather than duplicated. `nitinol-sqlx`'s `CheckpointConflict` names
  the checkpoint key it refused rather than a projection.

- **BREAKING** (`nitinol-saga`, `nitinol-macros`): `Saga::SubscribedEvent` and
  `Saga::ScheduledMessage` / `Saga::on_scheduled` are replaced by one
  associated type, `Saga::Subscribe: SagaSubscribe`, naming the saga's whole
  alphabet of inputs — every external event type it observes, plus its own
  time — instead of splitting them across a single upstream event type and a
  separate timer entry point. A coordinator observes the reply of whoever it
  addressed *and* the passing of its own deadline, which a trait naming only
  one upstream event type could not express.

  A user enum derives the alphabet with `#[derive(SagaSubscribe)]`: one
  newtype variant per external event type, and at most one
  `#[subscribe(deadline)]` variant naming the saga's own time as a
  `DeadlineMessage`. `DeadlineMessage::Codec` self-describes how that message
  is persisted, replacing the removed `ScheduledMessage: Serialize +
  DeserializeOwned` bound — a schedule fact is written through the same `Codec`
  discipline as every other persisted record, not through `serde_json` fixed
  by the trait. `DeadlineMessage::TYPE_NAME` / `DeadlineMessage::CODEC_NAME`
  carry that identity onto the wire itself: the `Scheduled` fact's
  `message_type` / `message_codec` fields, alongside `payload`, so a firing is
  checked against what the fact says rather than decoded under whatever
  alphabet happens to be linked into the reader. A stored identity that
  disagrees with the current declaration is refused (`ReadDeadlineError`)
  instead of being decoded under the wrong `Codec`. `Saga::correlate` and
  `Saga::handle` both `match` on
  `Self::Subscribe`, so a source added to the alphabet without a reaction
  leaves either `match` non-exhaustive at compile time.

  Each external variant is observed as a source of its own — its own
  `subscribed_to::<E>(subscription)` binding, its own cursor, its own runtime
  `DirectPollerProcess` — so one source stalling never stops another from
  progressing; there is deliberately no total order across sources. Binding
  is a typestate the derive generates (`SourceBindings` / `BindSource` /
  `AllSourcesSubscribed`): `spawn` exists only once every declared source has
  been bound, generalizing the existing single-source enforcement
  (`SubscriptionSet` / `SubscriptionUnset`) to an arbitrary alphabet. The
  `#[subscribe(deadline)]` variant is allotted no binding slot — a deadline is
  addressed to the instance that set it and never travels a subscription.

  `Saga::apply` is downgraded to a default no-op, so a stateless translation
  saga no longer writes an empty body to satisfy the trait. Its own event
  stream stays mandatory regardless: the delivery host consumes it and
  consumed positions are folded from it whether or not anything folds into
  in-memory state.

  The saga instance's producer changes from `Fn() -> S` to
  `Fn(SagaComponents<S>) -> S`: capabilities the framework resolves — today,
  `Deadline<M>` for an alphabet that declares `#[subscribe(deadline)]` —
  arrive as an argument instead of being captured by a closure built before
  the resolver that produces them exists. A saga using no capability writes
  `|_| S::default()`.

  Migration: replace `type SubscribedEvent = E;` with a
  `#[derive(SagaSubscribe)] enum` naming `E` as a variant and set `type
  Subscribe = ThatEnum;`. Replace a `type ScheduledMessage` / `on_scheduled`
  pair with a `#[subscribe(deadline)]` variant naming a `DeadlineMessage`
  type, and move timer wiring out of spawn builders (`with_scheduler`,
  removed — see Removed below) into `SagaComponents::deadline::<M>()` inside
  the producer, read and armed through `Deadline::pending` /
  `Deadline::set` / `Deadline::cancel`. Drop an `apply` body that did nothing.
  Update every producer closure to accept `SagaComponents<S>`.

- (`nitinol-saga`): the resident scheduler keeps its deadlines in deadline
  order and waits for the earliest one, instead of turning a hashed timing
  wheel.

  A wheel buys `O(1)` insertion and cancellation for millions of short-lived
  timers, and pays for it with a tick that runs whether or not anything is
  registered, a resolution quantised to that tick, and per-entry bookkeeping
  for any deadline past one revolution. Saga deadlines are the opposite
  regime — few, long-lived, and coarse, since delivery is already paced by the
  subscription's polling interval — so the price bought nothing. What replaces
  it is a `BTreeMap` keyed by deadline and a single `sleep_until` pointed at
  the earliest one: a scheduler holding no deadline arms no sleep and wakes
  never, a deadline hours or days out is just a later key with no revolutions
  to count, and cancelling one is a lookup by name and a removal rather than a
  stale entry filtered out later. Registration is `O(log n)`, which is the
  trade this regime is glad to make.

  A deadline's firing is now addressed to the saga *manager* together with the
  instance's `SagaId`, rather than to a proxy for the incarnation that
  registered it. A deadline outlives the instance that set it — that is what a
  deadline is for — so an instance passivated by
  `SagaManagerProps::with_instance_passivation` is restored from its own
  stream and then handed the firing, where before the firing reached a process
  that had already stopped. Such an instance consequently keeps its deadlines
  armed when it passivates; a standalone `SagaProps` saga, which has no
  manager to restore it, still releases its own as it stops.

  Nothing about where a deadline durably lives changes: the `scheduled` marker
  on the saga's own stream is still the record, written in the same atomic
  batch as the decision that set it, and the scheduler is still a cache in
  front of it that restores nothing of its own after a restart.

- (`nitinol-persistence`, `nitinol-saga`): the framework's own records are
  declared through one macro rather than four hand-written pieces each.

  `nitinol_persistence::reserved_event!` writes the `EventType` constant, the
  registry entry that puts the record in `EVENT_REGISTRY`, the symbol that
  claims its canonical path, and — for a record whose payload is a `oneof` —
  the arm name constants and the `arm()` that reports which one a value holds.
  The saga's outbox, timer, dead-letter and dead-letter-disposition records go
  through it, so the reserved constructors, the `#[distributed_slice]`
  placement, and the hand-written `arm()` match are no longer spelled at each
  declaration — and a framework record can no longer be given an identity
  without being collected under it. Every reserved path and every arm name is
  what it was; no stored row changes. `nitinol-saga` no longer depends on
  `linkme` directly.

- **BREAKING** (`nitinol-persistence`, `nitinol-contract`,
  `nitinol-eventsource`, `nitinol-saga`, `nitinol-macros`, `nitinol`): the
  `event_type` column holds one grammar, and every declaration is written down
  under exactly one path.

  An `EventType` is a `Family` and a `TypeName`, and nothing else. A `TypeName`
  is a single segment by construction, so a canonical path decomposes
  structurally and without ambiguity: the last segment is the type name, and
  every segment before it is the family. Which arm of an enum event a row holds
  is carried by the payload — the codec the declaration names is what reads it
  back — so the column names the declaration and the payload names the case.

  What this fixes is a grammar that had two readings of one string. A row of a
  struct event `C` in family `a.b` and a row of arm `C` of enum `b` in family
  `a` were both written down as `a.b.C`, and nothing in the path said which of
  the two a reader was holding. A registry refused to serve such a pair, so the
  collision surfaced as a build failure rather than as a misrouted row — but it
  surfaced at all only because two declarations could reach one path. They no
  longer can; the collision class is gone from the type level, and the only
  collision left is the one a reader could never disentangle anyway: two types
  declaring one family and one type name between them.

  **Journal migration.** Every row an enum event or a framework record wrote
  carries a path that no declaration answers for any more — `a.b.OrderEvent.
  Placed` where the declaration is now `a.b.OrderEvent`, and
  `nitinol.saga.schedule.scheduled` where the record is now
  `nitinol.saga.schedule`. Such a row fails its load as an unknown event type
  rather than being restored, so an existing journal has to have its
  `event_type` column rewritten to the declaring type's path before it is read
  by this version. The payloads are untouched: which arm a framework record
  holds was already in its `oneof`, and a user's enum arm was already in
  whatever its codec wrote.

  `LoadQuery::by_event_type` is unchanged in shape and narrower in effect: a
  declaration has no descendant path of its own, so it now selects the rows of
  that event type and no others. `by_event_type_prefix` is unchanged — a family
  prefix still selects every declaration beneath it, on segment boundaries.

- **BREAKING** (`nitinol-persistence`, `nitinol-macros`): the `nitinol`
  reserved namespace is refused by `Family::new` and `EventRegistryEntry::new`,
  not by the derive alone.

  Both constructors run inside the initializer of a `const`/`static`, so a
  reserved family is a compile error rather than a condition a running
  deployment discovers — and a hand-written `impl Event` is now bound by the
  same rule the derive already enforced, where before it was documentation. The
  root and the boundary rule stay defined once, beside `Family`;
  `is_within_reserved_namespace` is a `const fn` so both enforcement points can
  read it from there.

  The framework's own records reach the names the framework reserved through
  `nitinol_persistence::__private::{reserved_family,
  reserved_event_registry_entry}`, which waive the namespace rule and nothing
  else: a malformed family is still malformed. `__private` because it is not a
  user surface.

- **BREAKING** (`nitinol-contract`, `nitinol-eventsource`, `nitinol-saga`,
  `nitinol-macros`, `nitinol`): an event names the codec that writes it down,
  and codecs are no longer injected at wiring time.

  `Codec<T>` moves to `nitinol-contract` — `nitinol_eventsource::codec::Codec`
  and `nitinol::contract::Codec` both name it — and two traits gain an
  associated type: `Event::Codec: Codec<Self>` and
  `Snapshotable::Codec: Codec<Self::Snapshot>`. A hand-written impl adds one
  line; a derived one adds one attribute key, `#[event(family = "...", codec =
  MyCodec)]`, which is mandatory for the same reason `family` is — stable Rust
  has no associated-type defaults, so an omitted `codec` would be reported as a
  missing associated type instead of as the attribute its author left out.

  Every injection point is gone with it: `EventSourceSystem::with_codec` and
  the builder's `Unset` stage, `AggregateProps::with_codec` and its
  `CodecSet`/`CodecUnset` typestate, the snapshot codec argument of
  `AggregateProps::with_snapshot_persistor`, the codec argument of
  `ProjectorProps::with_event::<E>`, `SagaProps::with_codec`,
  `SagaManagerProps::with_codec` and their own `CodecSet`/`CodecUnset`, the
  upstream codec argument of `with_subscription`, `EventSourceSystem::codec`,
  and the `type Codec` of `SagaSystemExt` / `SagaDefaultStoreExt`.
  `EventSourceSystem`, `EventSourceSystemBuilder` and `SagaSpawn` each lose a
  type parameter as a result, and `SagaProps` / `SagaManagerProps` are left
  with subscription state alone.

  What the injection bought was the freedom to write one event type in two
  formats, which is not a freedom a stream can survive: a codec chosen at the
  wiring site has to agree with every other site that ever wrote or read that
  stream, and nothing checked that it did. Naming the codec on the event makes
  the agreement a property of the type — two aggregates spawned from one system
  now read and write their own streams in their own formats, and a projector
  subscribing to two event types decodes each with the codec its own type
  named. The type list a projection follows stays explicit, because which
  events it follows is a design statement; what reads them is not.

  `ErasedCodec` and the blanket impl that promoted a `Codec<E>` into it are
  removed — there is nothing left to erase a codec into. Classifying a codec
  failure stays on the interpreter's side: `nitinol_eventsource::codec::encode`
  and `::decode` call a named codec and report its failure as `CodecError`,
  which is where `CodecError::Encode` / `Decode` are still produced.

- **BREAKING** (`nitinol-eventsource`, `nitinol`): `AggregateProxy::ask` answers
  with the decision's output instead of the events it persisted. Its return
  type is `<A as Decider<C>>::Output`, and `AggregateProxy::tell` discards that
  output rather than the event list.

  `ask` returning `Vec<A::Event>` made every caller derive its answer from the
  facts — counting them, matching on them, or ignoring them and asking a query
  straight afterwards — even though the decider had already read exactly those
  facts to reach the answer it never got to state. Worse, the events were the
  aggregate's own record, so returning them made the caller's response shape
  and the stream's contents one thing: an event could not be renamed, split or
  reordered without breaking callers who never wanted to see it. `Decision`
  separates them — `Decision::persist(events).output(answer)` — and `ask`
  delivers the answer, exactly once, while the facts go to the stream.

  A command that has nothing to answer declares `type Output = ()` once on the
  impl, and its callers, which were already discarding the returned `Vec`, are
  unchanged apart from the type. A caller that did read the events either takes
  the answer it actually wanted as `Output`, or reads the stream, which is where
  events were always the authority.

- **BREAKING** (`nitinol-eventsource`, `nitinol`): a creation command that
  collides with an aggregate that already exists is reported as
  `AskError::AlreadyCreated` instead of succeeding with an empty event list.

  A conflict on the genesis sequence still means "already created" and still
  leaves the activation alive and unchanged (C-2 is otherwise intact). What
  changed is what the caller is told. Under the old answer no decision had been
  reached, yet the dispatch reported success — which was expressible only
  because the response was a list of events and the empty list was available to
  stand in for one. With `ask` answering with the decider's `Output`, reporting
  success would mean inventing an answer nobody decided, and a caller would
  believe it created what someone else did. Whether a redelivered creation is a
  duplicate to be ignored, a conflict to be surfaced or a race to be retried is
  the consumer's judgement, and it now sees the collision to make it.
  `AskError::AlreadyCreated.retryability()` is `Permanent`: an aggregate that
  exists will exist on the next attempt too.

- **BREAKING** (`nitinol-eventsource`, `nitinol`): `AskError::Effect` is
  replaced by `AskError::Persist(PersistError)`, and `EffectExecutionError` by
  `PersistError`. The old name covered a `Side` variant that no longer exists;
  what is left — a codec failure and a store append failure — is exactly what
  can go wrong writing an accepted decision down, so the type is named for
  that. `Retryability` is unchanged variant for variant: a sequence conflict and
  a backend failure stay `Transient`, a codec failure stays `Permanent`.

- **BREAKING** (`nitinol-eventsource`, `nitinol-saga`): dispatching a command to
  an aggregate now requires the decider's `Rejection` to be an error value —
  `<A as Decider<C>>::Rejection: std::error::Error + Send + Sync + 'static` on
  `AggregateProxy::ask`, `AggregateProxy::tell`, `AggregateTellTarget::tell`,
  `TellIntent::new`, `TellIntent::new_with_crash_restart` and
  `SagaEffect::tell`. The effectful `Decider` demanded the same bound on the
  associated type itself, so no existing decider is newly excluded; the bound
  has moved to the sites that actually need it. `nitinol_contract::Decider`
  stays free of it, because a decider being property-tested in isolation owes
  nobody a rendered refusal, whereas an interpreter that must return one to a
  caller — or report one that has no caller — cannot do its job without it.

- (`nitinol-eventsource`): an aggregate activation is supervised with
  `SupervisionStrategy::Resume` rather than the runtime default `Stop`.
  An aggregate names its own fatal conditions and signals them itself:
  `stop_self` on an overtaken append (C-1) and on a replay it could not finish.
  Every other outcome a handler reports as an error — a refused command, a
  creation that collided, a store that would not answer — leaves the state
  exactly as it was and says nothing about whether the activation can carry the
  next command. Under `Stop` a single business-rule refusal terminated the
  activation, so a rule that fires normally in production took every later
  command down with it and made a domain refusal indistinguishable from a lost
  stream.

- **BREAKING** (`nitinol-eventsource`): `AggregateTellTarget::aggregate_id_str(&self)
  -> &str` is replaced by `AggregateTellTarget::aggregate_id(&self) ->
  &AggregateId`. The accessor exists so a higher-level consumer (a saga's tell
  intent) can identify a target without a round-trip to the aggregate's
  process, but returning `&str` let a target hand back any string, including
  one that was never a real aggregate id — the id's provenance was lost at the
  trait boundary. Returning the typed `&AggregateId` keeps that provenance:
  the value a target reports is the same `AggregateId` its process was
  addressed by, not a reconstruction. There is no default implementation and
  none is planned — a defaulted body would let an implementor's omission
  compile instead of failing to build, silently reporting whatever the default
  picked. Implementors change their return type and, if they were formatting
  or cloning to produce the old `&str`, return the underlying `AggregateId`
  (or a reference to it) directly; `AggregateProxy`'s implementation already
  does this and needs no changes from its own callers. This is re-exported
  from the umbrella crate as `nitinol::eventsource::AggregateTellTarget`, so
  any out-of-tree implementor of the trait must update at the next compile.

- **BREAKING** (`nitinol-saga`): `SagaEffect::with_tells` is replaced by
  `SagaEffect::tell_intent(intent)`. The setter was only defined on the
  `Persist` branch and panicked on every other receiver, so whether a call was
  legal depended on the runtime variant the caller happened to hold. Once
  `combine` folds an adjacent `Persist × Persist` junction into one `Persist`,
  attaching a tell is composition, and composition is `combine`'s job:
  `tell_intent` builds its own single-element `Persist`, so there is no
  receiver left whose variant could make an attachment illegal and no builder
  call that panics because of one. It keeps the capability the setter carried
  and the typed `tell` builder cannot express — a `TellIntent::new` intent with
  no crash-restart payload. Callers rewrite `persist(e).with_tells(vec![a, b])`
  as `persist(e).combine(SagaEffect::tell_intent(a)).combine(SagaEffect::tell_intent(b))`.
  Note the semantic change this carries: `with_tells` *set* the list, so a
  second call dropped what the first attached, whereas `combine` concatenates
  and keeps both.

  `SagaEffect::with_schedules` had no equally-direct successor on `SagaEffect`
  itself: arming a deadline stopped being something a `handle` body builds by
  naming a `ScheduleSpec` of its own. `ScheduleSpec::new` is `pub(crate)` — the
  only way to obtain one is through `Deadline::set`, reached from the
  `Deadline<M>` component `SagaComponents::deadline` hands out, which already
  returns the `Persist` branch carrying the schedule. Callers that built a
  `ScheduleSpec` by hand move the timer's name, delay and message to a
  `#[subscribe(deadline)]` variant and call `Deadline::set` instead.

- (`nitinol-saga`): the `SagaEffect::persist_all` documentation now states what
  the interpreter does with an empty batch. It claimed an empty vector kept the
  "intent to persist zero events" visible to the interpreter, while a `Persist`
  whose `events`, `tells` and `schedules` are all empty has always taken the
  same no-op path as `SagaEffect::None`. Behaviour is unchanged; what an empty
  vector still buys is structural — the value stays a `Persist` that `combine`
  can fold tells and schedules into. Emptiness of `events` alone was never the
  condition, and is now documented as such: a branch carrying a tell but no
  user event is what `SagaEffect::tell` builds, a branch carrying a schedule
  but no user event is what `Deadline::set` builds, and either is always
  interpreted.

- (`nitinol-saga`): a saga whose stream carries the durable `Ended` marker now
  records what is still routed to it instead of always stopping outright. It
  starts in the drained lifecycle either way, so `Saga::handle` is never
  invoked again; a saga that owns its subscription still stops (nothing can
  reach it once the subscription is declined), while an instance behind a
  `SagaManagerProps` manager stays resident so the manager's deliveries land as
  dead letters on its own stream, and is reaped by passivation. A resident
  instance also starts its DLQ direct poller, so those dead letters reach a
  subscriber registered with `with_dead_letter_subscriber` like any other
  instance's do.

- **BREAKING** (`nitinol-saga`): correlation moved from the spawn wiring to the
  `Saga` trait. Subscribing to a source no longer takes a
  `Fn(&Event) -> Option<SagaId>` argument; the new required associated
  function `Saga::correlate(input: &Self::Subscribe) -> Option<SagaId>`
  answers it instead, once for the saga's whole alphabet rather than once per
  subscribed source. Deriving a business process instance's identity from an
  event is domain knowledge, not wiring, and it was previously duplicated at
  every spawn site. Implementors add `correlate` to their `impl Saga` —
  returning the instance's own `SagaId` reproduces the common closure — and
  drop the correlation closure from every subscription call. There is
  deliberately no default implementation: a defaulted `None` would silently
  discard every upstream event.

  `SagaProps::with_decode_failure_route` is **removed**, not kept on the
  builder: a decode failure has no typed input to correlate on, so there is no
  instance — resident or routed — it could be attributed to; it is reported
  through `tracing` and skipped, and its source's cursor advances past it.

- **BREAKING** (`nitinol-saga`): a saga is started by one verb, `host`, and a
  declared source is bound by one verb, `observing`.

  `SagaSystemExt::host::<S>(factory)` hands back the manager builder, and
  `SagaDeliveryExt::deliver::<S>()` its delivery-host counterpart. The two read
  as the pair they are: one starts the saga, the other starts the host that
  carries out what it decided. Binding a declared source is
  `SagaManagerProps::observing::<E>(Subscription)` on both the hosted builder
  and the store-bound one, so a wiring site says the same word wherever its
  journal comes from.

  There is one verb because there is one thing left to say. Everything the two
  former entry points differed in has been withdrawn over this release — the
  scheduler, the codec stage, the crash-restart factory, the enqueue policy,
  the dead-letter subscriber, the decode-failure route — and what remains at a
  wiring site is the binding of each declared source and the instances'
  passivation, which is one builder's worth. With nothing left to configure
  differently, a second entry point would only have been a second way to say
  the same thing.

  `host` always starts a manager. A saga whose `Saga::correlate` always answers
  the same `SagaId` is that manager with a single instance — the degenerate
  case rather than a separate mechanism — so that is how a process with one
  instance is now run, with no `SagaId` named at the wiring and no difference
  in what the instance does: same replay, same effect interpretation, same
  append ordering, same deadlines. What a deployment *can* still say about an
  instance is how long it stays resident, which is residency rather than
  behaviour.

  Migrating: `system.spawn_saga(id, producer).subscribed_to::<E>(sub)` becomes
  `system.host::<S>(producer).observing::<E>(sub)` and the `SagaId` is deleted
  (`correlate` already answers it); `system.saga_manager_props(producer)`
  becomes `system.host::<S>(producer)`;
  `system.saga_delivery_props::<S>()` becomes `system.deliver::<S>()`;
  `SagaProps::new(id, store, producer)` becomes
  `SagaManagerProps::new(store, producer)`; every `subscribed_to` becomes
  `observing`. A handle is a `SagaManagerProxy<S>` rather than a
  `SagaProxy<S>`, and carries the same `pid` and `stop`.

  One consequence is worth naming on its own, because it is a behaviour change
  and not a rename: a source's cursor is the manager's, so it starts where its
  `Subscription` said rather than being carried forward to what the saga's own
  stream records as consumed. That sweep from the configured position is what
  activates the instances that are not resident, and it costs no second
  decision — each instance still drops the records its own stream names as
  consumed, before `Saga::handle`. A restart therefore re-reads upstream
  history a standalone saga's own cursor used to skip. `Subscription::with_after`
  is still a floor and is still honoured exactly.

- (`nitinol-saga`): `Subscription::with_poll_interval(Duration)` names how
  often one declared source is asked.

  The observing side's counterpart of `SagaDeliveryProps::with_poll_interval`,
  and a deployment's choice for the same reason: a pull consumer trades latency
  for load on the store, and which way a deployment wants that is not something
  the framework can know. It is named per source rather than per saga, because
  the sources of one saga are observed independently and need not be read at
  one cadence — a quiet stream polled rarely beside a busy one polled often.

  A source that names no interval keeps the cadence `nitinol-eventsource`
  already polls at, which stays the sole owner of that default: naming nothing
  is not a way of naming something.

- **BREAKING** (`nitinol-saga`): removed the `Saga::State` associated type. It
  was never read by the crate — a saga's state is the implementor itself, which
  `Saga::apply` mutates through `&mut self`. Implementors delete their
  `type State = ...;` line; no other change is required.

### Removed

- **BREAKING** (`nitinol-contract`, `nitinol-eventsource`, `nitinol-saga`):
  every public entry point that named a store, a supplier or a persistor by
  hand is withdrawn. No alias and no deprecated shim answers for any of them, so
  a reference to one is a compile error.

  | withdrawn | what replaces it |
  |---|---|
  | `AggregateProps::<A>::with_snapshot_persistor(p)` | `type Recover = Latest;` on the aggregate — the system distributes the persistor |
  | `SnapshotPersistor::spawn(&ps, &persistence)` | `system.snapshot_persistor().await`, which answers the one process the system holds |
  | `SagaDeliveryProps::new(&persistence)` and its `spawn(&system)` | a saga's own spawn, which starts the manager and the host together |
  | `SagaSubscriptionExt` and `system.subscription(&key)` | `Subscription::stream(&key)` — a subscription names a stream key and a position, and the journal is the system's |
  | the store argument of `Subscription::stream` / `Subscription::global` | — |
  | the store argument of `AggregateProps::new`, `ProjectorProps::new` (the supplier), `DurableStream::new`, `DurableSubscription::new`, `SagaManagerProps::new` | the system named at the spawn |
  | `spawn(self, system: &ProcessSystem)` on `AggregateProps`, `ProjectorProps`, `DurableStream` and `SagaManagerProps` | `spawn(self, system: &EventSourceSystem<St>)` |
  | pinned activations — the reference `AggregateProps::spawn` on directly-built props handed back | every aggregate entry point resolves through the system's registry, so one identity has one activation per node whatever form its wiring was written in |
  | `Snapshotable::restore` | `Snapshotable::recover` |

  A second persistor is not offered rather than merely discouraged: the snapshot
  contract is written for a single consumer serialising its calls, so a path
  that could start a second process over one store would contradict it.

  A second activation of one stream is likewise not offered. It was reachable
  before as an explicit lifecycle, and both activations believed they were the
  only writer of their stream — so all but one of them lost an append and
  stopped. Wiring that genuinely wants two writers of one store builds two
  systems over it, which says so.

- **BREAKING** (`nitinol-saga`): `SagaDeliveryExt` and `system.deliver::<S>()`
  are withdrawn, and so is `SagaDeliveryProps<S, Cs, Hosted>` with its
  argument-free `spawn()`.

  They were the second half of a two-declaration saga. `deliver` was a trait of
  its own only because the delivery host needed the saga-offset slot and `host`
  did not; now that hosting a saga starts the host that carries out its
  decisions, `host` needs the slot too and there is nothing left for a separate
  trait to say. No public path starts a delivery host from a system alone.

  No alias and no deprecated shim answers for either name, so a reference to one
  is a compile error. A delivery host is started by the saga whose decisions it
  carries, from either entry point, and by nothing else — see the removal of
  `SagaDeliveryProps::new` / `spawn` below.

- **BREAKING** (`nitinol-persistence`): `provider::DynStore` is withdrawn, and
  the store that holds the journal alone is `store::Journal` itself.

  It existed to give a name to "a store whose journal is all there is", which is
  what wiring written before a deployment's store is known has to name — a
  saga's dispatch mapping, and `nitinol_eventsource::system::SystemHandle`. It
  held an `Arc<dyn EventStore>` and never called the backend's `Clone`, so it
  was the erasure and the sharing layer at once. `impl Store for Journal` is the
  same name with neither: `SystemHandle` is `EventSourceSystem<Journal>`, and
  `EventSourceSystem::erase_store` builds it from
  `PersistenceProvider::new(self.persistence.event_store())`. (`SystemHandle`
  and `erase_store` are since removed; `EventSourceSystem::to_contingent`
  answers a `ContingentSystem` instead. See the `SystemHandle` entry under
  Changed.)

- **BREAKING** (`nitinol-persistence`): the three blanket implementations that
  made a shared pointer a store — `impl<T: EventStore + ?Sized> EventStore for
  Arc<T>` and the same for `SnapshotStore` and `OffsetStore` — are withdrawn.

  Their stated motive was naming a store that is not `Clone`; what they became
  was the ordinary route for naming one that is, which is how the second layer
  of handle got everywhere. A backend is named by its own handle now, and
  `Arc<SomeStore>` satisfies no store trait. Code that wrapped a handle to be
  allowed to pass it drops the wrapper; code that wrapped one because its store
  genuinely cannot be cloned derives `Clone` over the state it shares, which is
  what `PRV-1` asks of it either way.

- **BREAKING** (`nitinol-persistence`): the `store::CheckpointScope` trait is
  withdrawn, with no replacement trait.

  The key an offset is filed under is the concrete `store::OffsetScope`, which
  owns the rendered string and is constructed one of two ways. A third-party
  consumer that implemented the trait to render a key of its own now calls
  `OffsetScope::new` with the name it was going to render; a framework-owned one
  calls `OffsetScope::framework_owned`. With the trait goes
  `CheckpointScope::checkpoint_key`, whose answer is `OffsetScope::as_str`, and
  `impl CheckpointScope for ProjectionId`, whose job is
  `impl From<&ProjectionId> for OffsetScope` in `nitinol-eventsource`.

- **BREAKING** (`nitinol-saga`): `SagaDeliveryScope` is withdrawn.

  It rendered a delivery partition's key and argued its own injectivity and
  namespace separation, both of which `OffsetScope` now owns. A caller that
  needs the key a partition records under — to seed a position, or to read one
  as an operator would — calls `SagaDeliveryId::offset_scope(partition)`, which
  asks `OffsetScope::framework_owned` for it. The rendered text has changed
  (`nitinol.saga-delivery.{id}.{partition}`), which is of no consequence given
  that the table it was written to cannot be read either.

  `SagaDeliveryId` itself stays, constraint-free, and is still a distinct
  newtype from `ProjectionId`.

- **BREAKING** (`nitinol-saga`): outbox push delivery is withdrawn, with no
  replacement surface of its own.

  Gone: `SagaEffect::tell` and `SagaEffect::tell_intent`, the `tells` field of
  `SagaEffect::Persist`, `TellIntent`, `CrashRestartFactory` with
  `SagaProps::with_crash_restart_factory` and
  `SagaManagerProps::with_crash_restart_factory`, the outbox executor process
  and its appender, `Saga::on_tell_failed`, `SagaContext::failed_tell_ids`, and
  the `nitinol.saga.outbox` declaration with every arm of it.

  What replaces it is the subscription-based delivery host that already ran
  beside it: `Saga::dispatch` is the pure mapping from one of the saga's own
  events to the commands it implies and whom each is addressed to, and
  `SagaDeliveryProps` starts the host that carries them. A saga therefore
  persists decisions and sets its own deadlines, and nothing else — "send this
  command" is no longer expressible from inside `handle`, which is what moves
  the knowledge of delivery (polling, the checkpoint, holding on a failure) out
  of the saga and into one owner.

  The old mechanism persisted a duplicate byte copy of a command as an outbox
  marker and asked the user to hand-write a `CrashRestartFactory` to rebuild it
  after a crash — an unnamed payload plus a user-written restore hook, with no
  precedent in the rest of the framework. Nothing takes its place because
  nothing needs to: the decision is durable before anything is delivered, and
  the host re-derives what follows from it on every read.

  There is deliberately **no** replacement hook for a transport failure.
  Notifying a saga that a command could not be carried out had it reacting to
  the framework's own plumbing; what a saga reacts to is a domain fact — the
  answer, or its own deadline passing.

- **BREAKING** (`nitinol-saga`): the persistent dead letter queue is withdrawn.
  The contract is not redefined elsewhere; it is abolished.

  Gone: `DeadLetterQueue` with `list` / `mark_processed` / `evict`,
  `SagaManagerProxy::dead_letter_queue`, `DeadLetterEvent`, `DeadLetterEntry`,
  `DeadLetterQuery`, `DeadLetterQueueError`, `SagaFailure`, `SourceContext`,
  `EnqueuePolicy`, `EnqueueDecision`, `SagaProps::with_enqueue_policy` and
  `with_dead_letter_subscriber` with their `SagaManagerProps` counterparts, the
  disposition mechanism, and the `nitinol.saga.dead_letter` /
  `nitinol.saga.dead_letter_disposition` declarations.

  It was a shop of type-less bytes kept for ever, and appending to it was a
  single point of failure on the saga's own startup and subscription path: a
  refused dead-letter append stopped a saga that was otherwise healthy. In its
  place, failure has two layers and each is observable where it belongs — see
  `SagaDeliveryProps` for the host's half, and `Saga::handle` for the saga's.

  `nitinol-runtime`'s `DeadLetterProcess` is a different mechanism — an
  in-memory, best-effort, system-wide signal for undeliverable messages — and
  is untouched.

- **BREAKING** (`nitinol-eventsource`, `nitinol-saga`): removed every entry
  point that named a store at the call, now that one provider supplies them:
  `EventSourceSystemBuilder::with_event_store`, the `StoreSet` / `StoreUnset`
  typestate markers, `EventSourceSystem::event_store`, the store-taking forms
  of `spawn_aggregate` and `aggregate_props`, `spawn_aggregate_with_store`,
  `aggregate_props_with_store`, `SagaDefaultStoreExt` with
  `spawn_saga_with_store`, and the store-taking form of
  `SagaSystemExt::spawn_saga`.

  The replacement is `with_persistence` on the builder and the supplier-resolved
  entry points beside it, so a stream cannot be half-moved: a per-spawn
  override only took effect on the first resolve of an identity, which left two
  activations writing to two worlds with nothing reporting it. Placing one
  aggregate's or one saga's stream in a different destination is now a second
  supplier, named as such, with `AggregateProps::new` or `SagaProps::new` built
  on the store it distributes. A system's own store is reached through
  `system.persistence().event_store()` where a raw handle is what a caller
  needs.

- **BREAKING** (`nitinol-persistence`, `nitinol-eventsource`, `nitinol-saga`,
  `nitinol-sqlx`): removed the supplier that was a trait over assembled `Arc`s,
  now that the store itself carries its identity: the `PersistenceProvider`
  trait and its `SnapshotStoreProvider` / `ProjectionCheckpointProvider` /
  `DeliveryCheckpointProvider` sub-traits, the `Persistence` assembly with
  `with_snapshot_store` / `with_projection_checkpoints` /
  `with_delivery_checkpoints` / `with_checkpoints`, the
  `SnapshotStoreProvided` / `ProjectionCheckpointsProvided` /
  `DeliveryCheckpointsProvided` slot markers, `InMemoryPersistence` with
  `Persistence::in_memory`, `EventSourceSystem::erase_persistence`, and
  `nitinol-sqlx`'s `postgres_persistence` with `PostgresPersistence`.

  The replacement is the `Store` / `CustomStore` / `PersistenceProvider` trio
  in the Added entry: `PersistenceProvider::new(InMemoryStore::default())` for
  the in-memory reference stores,
  `PersistenceProvider::new(PostgresStore::new(pool)?)` for Postgres, and
  `PersistenceProvider::new(CustomStore::builder().eventstore(e)…build())`
  where handles are named one by one. `erase_store` replaces
  `erase_persistence`, and `Unprovided` keeps its name and its meaning.

  Wrapping each store in an `Arc` inside the supplier made identity the
  caller's to establish: nothing stopped a store from being constructed twice
  and nothing said which of the two a wiring point had. A store that is
  `Clone`, with `PRV-1` read across that clone, is where the obligation
  belongs.

- **BREAKING** (`nitinol-saga`): removed `spawn_scheduler`. The resident
  scheduler is started by type, through `ProcessSystem::spawn_resident`, and
  `SchedulerProcess` is exported so a caller can name it.

  A spawn function of its own started a timer core on every call, so wiring
  two sagas meant either threading one proxy through the whole startup or
  silently running two cores. `spawn_resident` keys on the type: however many
  places ask, the first ask starts the one scheduler and every later ask
  resolves it.

  ```rust
  // before
  let scheduler = nitinol_saga::spawn_scheduler(&system).await;
  ```

  There is no caller-facing `after` for that snippet: `SagaProps::with_scheduler`
  and `SagaManagerProps::with_scheduler` are themselves removed, and
  `SchedulerProxy` is `pub(crate)` rather than exported.
  `spawn_resident::<SchedulerProcess>()` is now called by the framework alone,
  at every saga and manager spawn whose alphabet declares a
  `#[subscribe(deadline)]` variant, so a saga author never names
  `SchedulerProxy` and never decides whether to wire one in.

- **BREAKING** (`nitinol-persistence`, `nitinol-sqlx`): removed
  `EventRegistry::from_linked` and `EventRegistry::from_entries` from the
  public API. Building the registry a store serves its loads out of is the
  framework's own business: it is built once for the process, out of what the
  binary linked, and a store refers to it rather than constructing one.
  `EventRegistry::resolve`, `EventRegistryEntry` and `EVENT_REGISTRY` are
  unchanged, and a declaration still places its entry exactly as before.

  A caller that held a registry of its own has nothing to replace it with and
  needs nothing: `PostgresEventStore::new(pool)` takes the same argument and
  still refuses to open when two declarations claim one canonical path.
  `EventRegistryError` is now `Clone`, which is how a store reports a refusal
  it was handed by reference.

  Both names are reachable inside the framework through
  `nitinol_persistence::__private`, where the conformance suites judge the
  validation on its own; nothing there is a user surface or carries a stability
  promise.

- **BREAKING** (`nitinol-persistence`, `nitinol-contract`,
  `nitinol-eventsource`): removed every part of the event identity that named
  an enum arm — `Variant`, `TypeKey`, `EventType::{with_variant, variant,
  type_key}`, `ParsedEventType::variant` with its
  `from_struct_path` / `try_from_enum_arm_path` pair (one
  `ParsedEventType::from_path` replaces both, because a path now has one
  reading), `Event::variant` and `SystemEvent::variant`.

  A row carries the path of the type that wrote it, so there is no second
  identity for an arm to occupy. `#[derive(Event)]` no longer generates a
  `variant()` match and places one registry entry rather than one per arm; a
  hand-written `impl Event` or `SystemEvent` loses the method with it.
  Dispatch that compared `type_key()` — the projector's handler lookup and the
  saga's upstream subscription filter — compares the event type itself, which
  is the same comparison now that an identity has no third component.

  Replacing `event.variant()` at a write site means naming the declaration:
  `<E as Event>::EVENT_TYPE`, which is what `appending_system_event` and both
  persist paths now write into the column.

- **BREAKING** (`nitinol-eventsource`, `nitinol`): removed the effectful
  decision contract — `nitinol_eventsource::Decider`, the `Effect<E>` ADT
  (`None` / `Persist` / `Apply` / `Side` / `Sequence`, with `combine`,
  `flatten`, `tell` and `publish`), the `SideEffect` trait, `SideEffectError`
  and `Context`. The decision path now interprets `nitinol_contract::Decider`,
  which `nitinol-eventsource` re-exports together with `Decision` and
  `Accepting`.

  The old `decide` was `async`, was handed a `&mut Context`, and returned a
  description of machinery rather than a conclusion. Each of those let a
  decision do something a replay cannot reproduce. `async` invited a decider to
  consult the world, so replaying the same events into the same state could
  reach a different decision. `Effect::Sequence` let one command become several
  appends, so a reader could observe a decision's second fact without its first,
  and a crash between them left the stream in a state the decider never
  described. `Effect::Apply` moved state without writing anything down, so the
  next replay silently disagreed with the activation that had run. `Context`
  handed out the runtime's identity and sequence number — coordinates the
  machine assigns when it persists — and a domain that read them was writing
  rules against the machinery's bookkeeping. And there was no reply type at all:
  the caller received the events and was expected to work the answer out again.

  Implementors rewrite

  ```rust
  #[async_trait]
  impl Decider<Increment> for Counter {
      type Rejection = AtCeiling;
      async fn decide(&self, _: Increment, _: &mut Context)
          -> Result<Effect<Incremented>, AtCeiling>
      {
          Ok(Effect::persist(Incremented))
      }
  }
  ```

  as

  ```rust
  impl Decider<Increment> for Counter {
      type Output = u64;
      type Rejection = AtCeiling;
      fn decide(&self, _: Increment) -> Decision<Incremented, u64, AtCeiling> {
          Decision::persist(vec![Incremented]).output(self.value + 1)
      }
  }
  ```

  Variant by variant: `Effect::persist(e)` becomes
  `Decision::persist(vec![e]).output(..)`; `persist_all(v)` becomes
  `Decision::persist(v).output(..)`; `Effect::empty()` becomes
  `Decision::persist(Vec::new()).output(..)`, which is a legitimate acceptance
  that appends nothing (L-3); `Err(rejection)` becomes
  `Decision::reject(rejection)`; and a `Sequence` of several `Persist` branches
  becomes one `Decision::persist` carrying the events in order, which is
  persisted as a single atomic append (L-2).

  `Effect::Apply` has no replacement, and needs none: applying an event without
  persisting it is a plain `Aggregate::apply` call or a fold over events, and it
  was never something an interpreter should have been asked to do on a command's
  behalf.

  `Effect::Side` — including `Effect::tell` and `Effect::publish` — has no
  replacement inside a decision either. Reaching another aggregate belongs to a
  saga: `SagaEffect::tell(target, cmd)` writes an outbox marker in the same
  atomic append as the saga's own record, so the dispatch survives a crash and
  is arbitrated by a stream, where `Effect::Side` was a fire-and-forget future
  that vanished if the activation died between the append and the send, and that
  a duplicate activation performed twice with nothing detecting it.
  `examples/eventsource/5.aggregate-communication` is rewritten as that saga and
  doubles as the migration guide.

  `ctx.aggregate_id()` becomes a domain fact: an aggregate receives its
  identifier through its creation event and owns it in state after `apply`
  (L-9), rather than holding a handle the machinery passed in.
  `ctx.sequence()` has no replacement — it exposed the interpreter's own
  bookkeeping (L-8), and a domain that needs an order or a time states it as its
  own fact in an event.

  No deprecated adapter is provided; this is a single migration.

- **BREAKING** (`nitinol-eventsource`): the aggregate state serialization shape
  changed with the removal of `Context`, since an aggregate that used
  `ctx.aggregate_id()` now carries its identifier in its own state. Existing
  snapshots are invalid and must be discarded; affected aggregates rebuild from
  their events, which are unchanged. No snapshot schema migration is needed or
  offered.

- **BREAKING** (`nitinol-eventsource`, `nitinol`): removed the
  eventsource-resident query contract `nitinol_eventsource::Receive<M>`. The
  query path now interprets `nitinol_contract::Query<M>`, which
  `nitinol-eventsource` re-exports — so `nitinol_eventsource::Query` and
  `nitinol::eventsource::Query` resolve to the *same* trait item as
  `nitinol_contract::Query`, not to a forwarding wrapper.

  `Receive<M>` was `async`, took `&mut Context` and lived in the crate that
  runs an aggregate. A question asked of state produces no events and reaches
  no store, so none of that was ever needed to answer one — but the signature
  made it available, and a contract that names an await point and the runtime's
  identity cannot be implemented by a domain crate that stays runtime-free, nor
  reasoned about as a pure function of state. `Query::query(&self, msg)` is
  synchronous and takes the message alone. It also ends the name collision with
  `nitinol_runtime::process::Receive`, which every call site worked around by
  importing the eventsource trait under an alias.

  `AggregateProxy::exec` keeps its name, its call shape and its `ExecError`
  (`Domain` / `Send`), so callers are unchanged. Implementors rewrite

  ```rust
  #[async_trait]
  impl Receive<GetCount> for Counter {
      type Response = u64;
      type Error = std::convert::Infallible;
      async fn recv(&self, _: GetCount, _: &mut Context) -> Result<u64, Self::Error> {
          Ok(self.value)
      }
  }
  ```

  as

  ```rust
  impl Query<GetCount> for Counter {
      type Response = u64;
      type Error = std::convert::Infallible;
      fn query(&self, _: GetCount) -> Result<u64, Self::Error> {
          Ok(self.value)
      }
  }
  ```

  `Query::Response` and `Query::Error` carry no bounds, so a domain crate may
  answer with a non-`Send` value. The bounds the actor machinery needs to carry
  an answer back — `Response: Send + 'static`, `Error: std::error::Error + Send
  + Sync + 'static` — now sit on `exec` and on the process's query handler,
  where the carrying happens, rather than on the contract. An implementation
  that only ever answers through `exec` sees no difference; `Receive` required
  `Response: Sync` and `exec` does not, so this is a relaxation.

  The decision path made the same move; see the entry below for the effectful
  `Decider`, `Effect` and `Context`.

- **BREAKING** (`nitinol-saga`): removed `Saga::snapshot`, `Saga::from_snapshot`
  and the `SagaSnapshot` type. Snapshotting was never implemented: `snapshot`
  always returned `None` and the `from_snapshot` default panicked with
  `unimplemented!`, so an unimplemented feature was exposed on the user-facing
  trait. A saga replays from its own event stream. Snapshot support will return
  as a separate opt-in `SagaSnapshotable` extension trait, symmetrical to
  `nitinol_eventsource::Snapshotable`. Implementors that overrode either method
  delete their overrides; callers of `SagaSnapshot` have no replacement until
  that extension trait lands.

- **BREAKING** (`nitinol-saga`): the standalone saga spawn path is withdrawn,
  and with it the second entry point into the manager.

  Gone: `SagaSystemExt::spawn_saga`, `SagaSystemExt::saga_manager_props`,
  `SagaDeliveryExt::saga_delivery_props`, `SagaSpawn`, `SagaProps`, `SagaProxy`
  and `SagaManagerProps::subscribed_to`. What replaces every one of them is
  named in the `host` / `observing` / `deliver` entry under *Changed*, which
  also carries the call-by-call migration.

  A standalone spawn was a mechanism for something that was never a second
  kind of saga. "One resident instance" is what a `Saga::correlate` answering a
  single id already means, so the builder, the typestate carrier and the handle
  that served it were a parallel path to a result the manager reaches anyway —
  and the binding typestate was written out three times to keep them in step.
  There is one of each now, and the semantics that mattered are kept where they
  belong: the degenerate case is documented on `SagaManagerProps`, and the
  compile errors that pin binding completeness (a declared source left unbound,
  a partial binding, a double binding, an undeclared source) moved onto
  `host`'s own `spawn`.

  `nitinol-saga` keeps `SagaManagerProps::new(store, producer)` as the explicit
  form for a deployment whose instances journal into a destination of their
  own. `SagaProcess` itself is untouched as the manager's child.

  One crate-private consequence, listed because it withdraws a route rather
  than a name: `ScheduleDelivery::ToTheInstance` is gone with the builder that
  was the only thing to produce it. A deadline firing has one route — addressed
  to the manager with the instance's `SagaId` — and that is the route that
  restores a passivated instance before handing the firing over, which the
  withdrawn one could not do.

### Fixed

- (`nitinol-persistence`): the documentation of `LOAD-1` and of
  `LoadQuery::by_event_type` no longer says that a declaration's path has no
  descendant. A family may begin with another declaration's whole path, so
  naming a declaration's path also serves the rows of such a deeper
  declaration; a reader that wants the one declaration compares `event_type`,
  which `TypedLoad::read` does. The behaviour of `load` is unchanged.

- (`nitinol-saga`): a saga can deliver a command to a `Recover = Latest`
  aggregate. `SagaDelivery::new` no longer refuses one at compile time: the
  host reaches its targets through a `ContingentSystem`, which carries the
  deployment's snapshot slot, so the target recovers from the snapshot its
  typed system keeps. `SagaComponents::system()` reaches such an aggregate the
  same way. On a deployment whose store holds no snapshot slot, the delivery
  fails with the permanent `AskError::Activation`, the partition holds and the
  hold is reported, and `SagaDeliveryProxy::advance_offset` is the way past it.

- (`nitinol-saga`): a deadline firing is no longer closed out before the
  decision it produced is durable, so a firing whose decision could not be
  persisted is tried again instead of being lost.

  The `fired` fact of a schedule is to a firing what the consumed position is to
  an observed record — the row that says the input is dealt with — but it was
  appended *before* the deadline arm's effect was interpreted, to keep a
  same-name reset ordered as `Scheduled → Fired → (new) Scheduled` on the
  stream. Replay folds a `fired` fact by name, so once it landed the deadline
  was gone from the journal: a decision whose append then failed — a crash, or
  simply the staged retries running out — left the firing settled, the decision
  in no store, and the saga waiting on an input that was never coming. Deadlines
  were the one input delivered at-most-once, and the only way a saga observes
  that an answer never came.

  The firing's effect is now interpreted first, and the `fired` fact is appended
  after it, only when there is something left to close out. It is withheld where
  the effect's append did not land — the schedule fact stays unfired, so a later
  activation re-arms the deadline (at once, its due time being past) and decides
  it again — where the arm re-set the same `TimerName` and that fact landed,
  since replacing a schedule by name already supersedes the old deadline, and
  where the saga terminated on the firing. A same-name reset is judged by the
  schedule fact that actually became durable rather than by what the effect
  asked for, so a reset the store refused does not pass for one that took
  effect.

  Firing is therefore at-least-once: a stop between the decision landing and the
  `fired` fact landing repeats the firing, and a deadline arm has to tolerate
  seeing the same one twice. Nothing is retried while the failing incarnation is
  still alive; the retry is a later activation.

  Three firings that previously vanished are now settled once, matching how the
  upstream path settles a record it cannot decide from: one the deadline arm
  returns `Err` for, one whose schedule fact names a message identity the
  alphabet no longer declares, and one whose effect writes nothing. Each used to
  leave no `fired` fact and so was re-armed and repeated by every later
  activation; each now leaves that fact and nothing else.

- **BREAKING** (`nitinol-eventsource`, `nitinol-persistence`): a projector no
  longer lets its subscription move past an event it failed to apply. Under
  `AtLeastOnce` and `ExactlyOnce`, the delivery engine already declined to
  advance the checkpoint on a failed application, but `ProjectorProcess::recv`
  returned `Ok(())` regardless — its `Receive<LoadedEvent>::Error` was
  `Infallible`, so it had no way to say otherwise — and the `DirectPoller`
  advanced its cursor on that `Ok`. The failed event was then overtaken by the
  next one, which saved a higher checkpoint, and the failed event was never
  redelivered: a restart skipped it too, because it now sat below the
  checkpoint. Events were lost permanently and silently.

  `recv` now reports an unapplied event by returning
  `error::ProjectionNotSettled`, which is what the poller already reads as
  "hold the cursor". The projector is spawned with
  `SupervisionStrategy::Resume` so that reporting a failure does not also stop
  the projector and cascade-stop the poller that owes the retry.

  The consequence is deliberate and worth planning for: under `AtLeastOnce` and
  `ExactlyOnce`, an event that can never succeed — an undecodable payload, a
  record the read model always rejects — now stops that projection rather than
  being dropped from it. It is retried, and warned about, once per poll
  interval, and nothing behind it is applied. `AtMostOnce` is unchanged: it
  saves the checkpoint before the handler and still moves on from a failed one.

  Two cases that previously had no stated answer now have one. `ExactlyOnce`
  **without** a `TxProvider` takes the `Result` of `project()` as the whole
  account of what happened — `Err` holds the cursor — while the framework still
  saves no checkpoint in that mode. A failed `TxProvider::commit` is read as
  **uncommitted**: `commit` consumes the transaction and answers with a single
  `Err`, so a rejected commit and a commit whose reply was lost are
  indistinguishable, and the reading that cannot lose the event is the one
  taken. An `ExactlyOnce` projector therefore degrades to at-least-once across
  an unknown commit.

  `Receive<LoadedEvent>` for `ProjectorProcess` changes its `Error` associated
  type from `std::convert::Infallible` to
  `nitinol_eventsource::error::ProjectionNotSettled`. Code that spawns
  projectors through `ProjectorProps` is unaffected; code that named that
  associated type, or that called `ask` on a projector proxy and matched on the
  resulting error, sees the new type.
