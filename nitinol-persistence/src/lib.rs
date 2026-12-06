//! Persistence abstractions for the `nitinol` framework.
//!
//! This crate defines the storage traits consumed by `nitinol-eventsource`:
//!
//! | Trait / Type | Purpose |
//! |---|---|
//! | [`store::EventStore`] | Append and load domain events |
//! | [`store::SnapshotStore`] | Save and load aggregate snapshots |
//! | [`store::OffsetStore`] | Track a consumer's place in a set of streams (a snapshot is one stream's fold) |
//! | [`store::OffsetScope`] | The key a consumer's progress is filed under |
//! | [`store::DeliveryMode`] | Delivery guarantee: `AtMostOnce` / `AtLeastOnce` / `ExactlyOnce` |
//! | [`provider::Store`] | Hold the stores above, as one cloneable handle per deployment |
//! | [`provider::CustomStore`] | Assemble a store by naming one handle per slot |
//! | [`provider::PersistenceProvider`] | Distribute what a store holds to the framework's wiring |
//!
//! An in-memory reference implementation is provided under [`store`] for
//! use in tests and examples, and [`store::InMemoryStore`] is a whole store
//! over it.  Neither is intended for production use.
//!
//! # Getting started
//!
//! Appending an event to a stream and loading the stream back:
//!
//! ```
//! use bytes::Bytes;
//! use futures_util::TryStreamExt;
//! use nitinol_persistence::store::{EventStore, InMemoryEventStore};
//! use nitinol_persistence::{
//!     AggregateId, AppendingEvent, EventType, Family, LoadQuery, MediaType, TypeName,
//! };
//!
//! #[tokio::main]
//! async fn main() {
//!     let store = InMemoryEventStore::default();
//!     let id = AggregateId::new("counter-1");
//!     let event = AppendingEvent {
//!         sequence: 1,
//!         event_type: EventType::new(Family::new("counter"), TypeName::new("incremented")),
//!         content_type: MediaType::new("application/octet-stream"),
//!         revision: 1,
//!         payload: Bytes::new(),
//!         occurred_at: jiff::Timestamp::now(),
//!     };
//!
//!     store.append(id.as_str(), vec![event]).await.expect("append failed");
//!     let stream = store.load(LoadQuery::by_stream(&id)).await.expect("load failed");
//!     let events: Vec<_> = stream.try_collect().await.expect("collect failed");
//!     assert_eq!(events.len(), 1);
//! }
//! ```
//!
//! # Backends
//!
//! A backend implements [`store::EventStore`], [`store::SnapshotStore`] and
//! [`store::OffsetStore`]; the Postgres backend is `nitinol-sqlx`. To write
//! your own, implement them against your storage engine, then either implement
//! [`provider::Store`] over them or name your handles in a
//! [`provider::CustomStore`] — and hand the result to
//! [`provider::PersistenceProvider::new`], which is what every wiring point in
//! the framework resolves its stores from.
//!
//! All three store traits carry behavioural contracts a backend has to
//! reproduce, stated as labelled clauses on the trait itself:
//! [`store::EventStore`] carries `OCC-1` … `OCC-5`, `LOAD-1`, `HEAD-1`,
//! `HEAD-2` and `ENV-1`,
//! [`store::SnapshotStore`] carries `SNAP-1` … `SNAP-4` and `ENV-2`, and
//! [`store::OffsetStore`] carries `OFS-1` … `OFS-6`.  One OCC clause is
//! broken silently by the most obvious way to number events in a relational
//! store, and one `OFS` clause by the most obvious way to read a missing row.
//! [`provider::Store`] carries `PRV-1` … `PRV-5` for the layer above them —
//! what distribution, identity and slot independence mean, and what a single
//! supplier is explicitly not.
//! `nitinol-store-conformance` is those contracts as a suite to run against
//! your implementation.
//!
//! [`store::TypedLoad`] carries `LOAD-2`, reading the rows of one event type
//! back as that type out of a [`LoadQuery<Typed<E>>`](LoadQuery) built by
//! [`LoadQuery::of`]. A store receives the same query with the type's path as
//! its prefix, so `LOAD-2` is derived from [`store::EventStore`] rather than
//! owed by a backend, and the suite does not hold it against yours.
//!
//! What the clauses fix is each store on its own.  A contract that holds only
//! for a store *together with* the machinery driving it — that a projection's
//! result and the offset covering it settle in one transaction — is fixed
//! against a supplier and a projector at once instead; each trait's
//! documentation names where.
//!
//! # What a row states about itself
//!
//! A stored row states three things about its payload beside the bytes: the
//! path of the declaration it was written by, the content type the payload is
//! written in, and the revision of that declaration's wire shape it is written
//! at. A snapshot states the same three about the value it holds. The writing
//! side takes all three from the declaration —
//! [`AppendingEvent::of`] does it for an event — so a user writes none of
//! them. The reading side compares the content type and the revision with the
//! declaration it reads into before decoding, through [`envelope`]: a row of
//! another format or of another revision is told apart from bytes that are
//! corrupt, and a snapshot that is not current is treated as absent. Because
//! the row says what it is, a reader that has no Rust declaration at hand can
//! still choose a decoder from the row alone.
//!
//! # Event identity
//!
//! The identity a stored row carries — [`EventType`] and its [`Family`] and
//! [`TypeName`], the [`MaterializedPath`] it is written down as, the
//! [`EventRegistryEntry`] a declaration tells the machinery what it is with, and
//! the reserved-namespace rule — is defined by `nitinol-contract`, as part of
//! what a domain promises the machinery. This crate re-exports it because an
//! event type is part of the shape of a row: a backend that depends on this
//! crate alone names the same types the domain declared.
//!
//! # Reserved namespace
//!
//! `nitinol` is reserved for the framework's own records, across **both** the
//! stream-key space and the event-type space — a single law with two
//! enforcement points, because the two spaces learn a name at different times.
//! The law is `nitinol-contract`'s, and so is the event-type enforcement point:
//! an event `family` inside it is refused by [`Family::new`] while the constant
//! holding it is evaluated. The stream-key enforcement point is here: an
//! identifier inside it is refused when it is constructed. See [`reserved`] for
//! the boundary rule, the constant, and the way the framework's own records get
//! the names they reserved.
//!
//! # What the registry is for
//!
//! A store parses the event type column into a [`MaterializedPath`] once, at
//! its boundary, and a [`LoadedEvent`] carries that path as it is. A row of a
//! type this binary does not declare is loaded like any other: knowing a type
//! is the business of a typed read, which keeps the rows whose path
//! [`matches`](MaterializedPath::matches) the type it reads, and of a
//! projector's table of handlers — not of the store.
//!
//! [`EventRegistry`] is the declarations this binary linked, enumerated in
//! place of reflection and looked up by [`DeclarationKind`] and path. What it
//! lists is collected by the linker rather than registered by hand: a
//! declaration places the [`EventRegistryEntry`] the contract defines in
//! [`EVENT_REGISTRY`], which this crate owns, and [`linked_registry`] builds
//! one registry per process out of what the binary linked. Building it is also
//! where two declarations of one kind claiming one path are refused. See
//! [`EVENT_REGISTRY`] for what link-time collection does not reach.
//!
//! # One declaration of each kind per canonical path
//!
//! An event and a snapshot value may share a path; two declarations of one
//! kind claiming one path are refused twice over: each carries an
//! exported symbol named after its path, so the second is a definition rustc
//! refuses within a crate and the linker refuses across crates — and the
//! registry the process builds refuses the entries as well. The second layer
//! is not a spare: link-time detection has holes (static libraries linked
//! together need not report a duplicate), and an entry placed by hand rather
//! than derived carries no symbol at all.

#![warn(missing_docs)]

pub mod envelope;
pub mod error;
pub mod provider;
pub mod reserved;
pub mod store;

mod event;
mod event_registry;
mod event_symbol;
mod id;
mod query;
mod snapshot;

/// The way the framework's own records carry the names the framework reserved,
/// and nothing a user writes.
///
/// [`Family::new`] and [`EventRegistryEntry::event`] refuse the `nitinol`
/// namespace, which is the point of reserving it. The framework persists
/// records under exactly those names, so it needs constructors that waive the
/// namespace rule — and only that rule. Those constructors are
/// `nitinol-contract`'s, since they build its identity types; the framework
/// reaches them here, beside the registry machinery they feed.
///
/// No stability is promised for anything below.
///
/// Building a registry out of entries handed over by hand is here too: it is
/// how the suites that judge the registry's validation reach it on its own.
#[doc(hidden)]
pub mod __private {
    pub use linkme;

    pub use nitinol_contract::__private::{reserved_event_registry_entry, reserved_family};

    pub use crate::event_registry::event_registry_from_entries;
    pub use crate::event_symbol::{
        is_verbatim_event_symbol, is_verbatim_event_symbol_byte, EVENT_UNIQUENESS_SYMBOL_PREFIX,
        SNAPSHOT_UNIQUENESS_SYMBOL_PREFIX,
    };
}

pub use event::{AppendingEvent, LoadedEvent};
pub use event_registry::{linked_registry, EventRegistry, EventRegistryError, EVENT_REGISTRY};
pub use id::AggregateId;
// The event identity is defined by `nitinol-contract`, as what a domain
// promises the machinery, and named here too because it is part of the shape
// of a stored row.
pub use nitinol_contract::{
    is_within_reserved_namespace, DeclarationKind, EventRegistryEntry, EventType, Family,
    MaterializedPath, MaterializedPathParseError, MediaType, ParsedEventType, TypeName,
    RESERVED_NAMESPACE,
};
pub use query::{AppendOutcome, LoadQuery, Typed, Untyped};
pub use reserved::reject_reserved_id;
pub use snapshot::PersistedSnapshot;
