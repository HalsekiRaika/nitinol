//! A Postgres [`EventStore`], [`SnapshotStore`] and [`OffsetStore`] for
//! `nitinol`, built on `sqlx`.
//!
//! [`EventStore`]: nitinol_persistence::store::EventStore
//! [`SnapshotStore`]: nitinol_persistence::store::SnapshotStore
//! [`OffsetStore`]: nitinol_persistence::store::OffsetStore
//!
//! # Getting one running
//!
//! ```rust,no_run
//! use nitinol_persistence::provider::PersistenceProvider;
//! use nitinol_sqlx::{sqlx::postgres::PgPoolOptions, PostgresEventStore, PostgresStore};
//!
//! # async fn wire(url: &str) -> Result<(), Box<dyn std::error::Error>> {
//! let pool = PgPoolOptions::new().connect(url).await?;
//! PostgresEventStore::migrate(&pool).await?;
//!
//! // [`PostgresStore`] is this backend as one store: every slot — the
//! // journal, the snapshot store and both offset slots — over one database.
//! let persistence = PersistenceProvider::new(PostgresStore::new(pool)?);
//! # Ok(())
//! # }
//! ```
//!
//! `migrate` records what it applied in `nitinol_migrations` rather than
//! sqlx's default `_sqlx_migrations`, so an application's own
//! `sqlx::migrate!()` can run against the same database.
//!
//! Nothing is registered: the event types the store serves are the ones this
//! binary linked. `#[derive(Event)]` writes that declaration for a domain type,
//! and the framework writes it for the records it journals itself.
//!
//! # What a row states
//!
//! Every journal row carries `content_type` — the media type its payload is
//! written in — and `revision` — the revision of the declaration's wire shape
//! it is written at — beside its `event_type`. A reader in any language can
//! therefore choose a decoder from those two columns alone, without the Rust
//! declaration in hand. A snapshot row carries the same two and the
//! `snapshot_type` path of the value it holds.
//!
//! Migration 5 adds those columns as required, with no default, so it fails on
//! a table that already holds rows. Before upgrading such a database, move the
//! journal's rows aside and empty the journal and snapshot tables, run
//! `migrate`, and put the journal's rows back with `content_type` and
//! `revision` filled `event_type` by `event_type` — the content type that
//! event's codec writes in and the revision its declaration is at. A row whose
//! format nobody can state gets `application/octet-stream` and revision 1;
//! reading it then stops with a content type mismatch instead of decoding
//! bytes under a guess. Snapshots need no backfill: they are a cache, and the
//! aggregates replay from their events.
//!
//! The pool is the caller's. The concurrency the store is judged on is the
//! concurrency the pool allows, so how many connections a deployment gives it —
//! and how it authenticates — stays a decision this crate does not make. `sqlx`
//! is re-exported so that pool is built against the same version this crate
//! links.
//!
//! # Snapshotting
//!
//! [`PostgresSnapshotStore`] keeps one row per aggregate, so a save replaces
//! the snapshot before it and `load_latest` answers with whichever save came
//! last — a save at a position the stored snapshot has already reached, or
//! behind it, included. The snapshot contract leaves that clause to a backend
//! and this one answers it the way the in-memory store does, so a deployment
//! moving between the two finds its snapshots behaving the same way for it.
//! `PostgresEventStore::migrate` creates the table it uses.
//!
//! # Projecting with `ExactlyOnce`
//!
//! [`PostgresOffsetStore`] keeps a projection's offset in the same
//! database as the journal, and its `Tx` is a `sqlx` transaction, so the
//! read-model update and the offset that covers it can be one commit.
//! `PostgresEventStore::migrate` creates the table it uses.
//!
//! The transaction itself is the caller's. This crate defines no `TxProvider`:
//! that trait belongs to `nitinol-eventsource`, and a provider that depended on
//! the interpreter to implement it would invert the layering. Over a `PgPool`
//! it is `begin`, `commit` and `rollback` and nothing besides — see the crate
//! README for the implementation to copy, and for what a projection has to hold
//! to for `ExactlyOnce` to mean what it says.
//!
//! [`ProjectorProps::with_tx_provider`] requires the offset store's `Tx` to
//! be the provider's, so a pairing that would not share a transaction does not
//! compile.
//!
//! [`ProjectorProps::with_tx_provider`]: https://docs.rs/nitinol-eventsource
//!
//! ## An offset moves forward or not at all
//!
//! A save carrying a sequence the consumer has already reached, or one behind
//! it, is refused as [`OffsetConflict`] — never absorbed as a successful
//! no-op. Such a save means another writer holds that key, and under
//! `ExactlyOnce` the refusal is what rolls the read-model update back, so a
//! second writer becomes something someone can see rather than a counter
//! incremented twice. Refusing is this backend's answer to `OFS-4`, which
//! leaves the answer open; a consumer does not stop on it and saves again at
//! its next move forward.
//!
//! The refusal is worth telling apart from the other way a save fails. A
//! [`OffsetConflict`] says another writer holds this key, so retrying *this*
//! save reaches the same refusal; what moves the offset on is the consumer's
//! next move forward. Anything else — a dropped connection, a database that was
//! not there — arrives as the `sqlx` error that raised it, and a retry may well
//! clear it. Both reach a caller as [`OffsetError::Backend`], so which one it
//! is, is a `downcast_ref` away:
//!
//! ```rust,no_run
//! use nitinol_persistence::error::OffsetError;
//! use nitinol_sqlx::OffsetConflict;
//!
//! # fn classify(failure: &OffsetError) -> &'static str {
//! let OffsetError::Backend(cause) = failure;
//! if cause.downcast_ref::<OffsetConflict>().is_some() {
//!     "another writer holds this key; the consumer saves again when it moves on"
//! } else {
//!     "the database was not reachable; this one is worth retrying"
//! }
//! # }
//! ```
//!
//! [`OffsetError::Backend`]: nitinol_persistence::error::OffsetError::Backend
//!
//! ## What the rule does and does not guarantee
//!
//! It detects a duplicate and an offset going backwards. It is not a general
//! answer to running one projection from two places: a sequence genuinely past
//! the offset is taken from whoever saves it, and a projector holds the
//! offset it loaded at startup in memory. `ExactlyOnce` is guaranteed for a
//! single consumer per offset scope; the refusal above is what makes a second
//! writer visible, not a licence to run one.
//!
//! # What a stream key has to be
//!
//! A stream key is unique across the whole store, not merely within a kind of
//! stream. Aggregates and sagas are journalled side by side in one table, keyed
//! by nothing but the string the caller appends under, so two of them sharing a
//! key share a stream: their sequence numbers collide and each refuses the
//! other's appends.
//!
//! # What a loaded event type is
//!
//! The event type column is parsed into a
//! [`MaterializedPath`](nitinol_persistence::MaterializedPath), the owned form
//! of an [`EventType`](nitinol_persistence::EventType), once, at the store's
//! boundary, and a loaded row carries that path. An append writes a
//! declaration's path as it is, so the column holds the text the declaration
//! spells. A row of a type this binary does not declare is loaded as it is;
//! knowing a type is the job of a typed read, which keeps the rows whose path
//! equals the one the type it reads declares, and of a projector's table of
//! handlers — not of the store. A column that is not a
//! path at all fails that row's load as [`MalformedEventType`], and the rows
//! around it are still served.
//!
//! The declarations this binary linked
//! ([`linked_registry`](nitinol_persistence::linked_registry)) are consulted by
//! [`PostgresEventStore::new`] only to refuse two of one kind claiming one
//! path; no row is restored through them.

#![warn(missing_docs)]

#[cfg(feature = "postgres")]
mod postgres;

#[cfg(feature = "postgres")]
pub use self::postgres::{
    MalformedEventType, OffsetConflict, PostgresEventStore, PostgresOffsetStore,
    PostgresSnapshotStore, PostgresStore,
};

/// The `sqlx` this crate links, so a caller builds the pool it is handed
/// against the same version.
#[cfg(feature = "postgres")]
pub use sqlx;
