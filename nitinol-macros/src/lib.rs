//! Derive macros for the `nitinol` event-sourcing framework.
//!
//! Three derives live here, and they differ in kind. `#[derive(Event)]` and
//! `#[derive(Snapshot)]` are sugar: each writes an impl a person could have
//! written, and a hand-written one is equally valid. `#[derive(SagaSubscribe)]`
//! writes a *type* as well — the binding typestate carrying one slot per
//! declared source. Each is documented on its own derive.
//!
//! `#[derive(Event)]` is pure sugar for the hand-written `impl Event` pattern:
//! it generates the `EVENT_TYPE` const, the `REVISION` const when
//! `#[event(revision = N)]` names one, and the associated `Codec`. It provides
//! no macro-specific behaviour — hand-written implementations remain equally
//! valid. `#[derive(Snapshot)]` is the same for a snapshot value, with
//! `#[snapshot(...)]` and `SNAPSHOT_TYPE`.
//!
//! An enum is named after the enum, not after whichever arm a value happens to
//! hold: a row carries the declaration's path, and which arm it holds is
//! carried by the payload the named codec wrote.
//!
//! Alongside the impl it places one
//! `nitinol::contract::EventRegistryEntry` in
//! `nitinol::persistence::EVENT_REGISTRY`, carrying the one canonical path a
//! stored row of this type can carry, the revision, and the content type the
//! codec's `Format` names. That is what lists the declaration in
//! `nitinol::persistence::linked_registry()` with nothing registered by hand,
//! and a hand-written `impl Event` places the same entry itself.
//!
//! It also exports one symbol named after that path, which is what makes a
//! second declaration of the same path a build failure rather than a
//! deployment that restores one declaration's rows as the other's. See the
//! `Event` derive for the two messages that collision is reported with.
//!
//! The family segment cannot be recovered from a type's module path by a
//! proc-macro derive, so it is supplied explicitly via `#[event(family = "...")]`.
//! The codec is supplied the same way, by `#[event(codec = ...)]`, and copied
//! into `type Codec` verbatim: which format writes an event down is a decision
//! the domain makes, and there is nothing in the shape of a type for a derive to
//! infer it from.
//!
//! The derive needs only `nitinol` with its `contract` feature; applying it
//! never obliges the user to enable `eventsource` — and with it Tokio.
//!
//! # Reserved namespace
//!
//! `nitinol` is reserved for the framework's own records in both the stream-key
//! and the event-type space; the law is part of the event identity
//! `nitinol-contract` defines.  Here the family is a literal known at expansion
//! time, so the derive reads the same central rule
//! (`nitinol_contract::is_within_reserved_namespace`) and
//! refuses it before expansion: a family inside the reserved namespace is a
//! compile error reported at the derive site, not a runtime surprise.
//!
//! A hand-written `impl Event` bypasses this derive, but not the rule: it still
//! has to build its `EventType` through `EventType::new` and its registry entry
//! through `EventRegistryEntry::event`, and both panic while the constant holding
//! them is evaluated if the path lies in the reserved namespace — a compile
//! error of a different shape, not a documentation-only convention.

#![warn(missing_docs)]

mod declaration;
mod subscribe;

use proc_macro::TokenStream;
use syn::{parse_macro_input, DeriveInput};

/// Derives `nitinol::contract::Event` for a struct or enum.
///
/// Requires `#[event(family = "...", codec = ...)]`. A struct and an enum get
/// the same shape of identity: the attribute's family, and the type's own
/// identifier.
///
/// `#[event(revision = N)]` may follow, with `N` an integer literal of at least
/// 1, and becomes `const REVISION: u32 = N`. Without it no `REVISION` is
/// written and the trait's default of 1 applies.
///
/// # One declaration per canonical path
///
/// A canonical path answers for one event type, so two declarations claiming
/// one family and one type name between them are refused before the program
/// runs. The derive exports a symbol named after the path — `_nitinol_event_`
/// and the path itself — so the second declaration is a symbol already defined.
///
/// Within one crate that is a `rustc` error at the second declaration:
///
/// ```text
/// error: symbol `_nitinol_event_shop.order.Opened` is already defined
///   --> src/billing.rs:24:21
///    |
/// 24 |     #[derive(Clone, Event)]
///    |                     ^^^^^
///    |
///    = note: this error originates in the derive macro `Event` (in Nightly builds, run with -Z macro-backtrace for more info)
/// ```
///
/// Across crates it is the linker's duplicate-symbol error, reported once the
/// two objects meet:
///
/// ```text
/// error: linking with `cc` failed: exit status: 1
///   |
///   = note: rust-lld: error: duplicate symbol: _nitinol_event_shop.order.Opened
///           >>> defined at libshop_orders.rlib(shop_orders.o)
///           >>> defined at libshop_billing.rlib(shop_billing.o)
/// ```
///
/// Either message names the path both declarations claimed; renaming the
/// family or the type of one of them is what resolves it. Which module a type
/// is defined in is no part of its identity, so moving one of them does not.
///
/// # Why the registry still refuses the same collision
///
/// Link-time detection is the first of two layers, not the only one. It has
/// holes — static libraries linked together need not report a duplicate at all
/// — and an entry placed by hand rather than derived carries no such symbol.
/// The registry the framework builds for the process therefore runs the same
/// check over the entries it collected, and a store opened over a binary whose
/// declarations collide refuses to open.
#[proc_macro_derive(Event, attributes(event))]
pub fn derive_event(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    declaration::expand(&declaration::EVENT, input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives `nitinol::contract::Snapshot` for a struct or enum snapshot value.
///
/// Requires `#[snapshot(family = "...", codec = ...)]`, and takes an optional
/// `revision = N` as `#[event(...)]` does. The path is the attribute's family
/// and the type's own identifier, by the grammar an event's path follows, and a
/// family inside the `nitinol` reserved namespace is refused at the attribute.
/// A union is refused.
///
/// Alongside the impl it places one `nitinol::contract::EventRegistryEntry` of
/// kind `Snapshot` in `nitinol::persistence::EVENT_REGISTRY`, and exports one
/// symbol named `_nitinol_snapshot_` and the path, so two declarations of one
/// snapshot path fail the build as two event declarations of one path do.
///
/// A hand-written `impl Snapshot` is equally valid; it places its own entry and
/// symbol if it wants them.
#[proc_macro_derive(Snapshot, attributes(snapshot))]
pub fn derive_snapshot(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    declaration::expand(&declaration::SNAPSHOT, input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives `nitinol::saga::SagaSubscribe` for an enum declaring the whole
/// alphabet of inputs a saga reacts to.
///
/// Each newtype variant names one input type: an event type the saga observes
/// as a source of its own, or — with `#[subscribe(deadline)]`, at most once —
/// the message a deadline of the saga's own carries.
///
/// ```text
/// #[derive(SagaSubscribe)]
/// enum ReservationInput {
///     Order(OrderPlaced),
///     Stock(StockReserved),
///     #[subscribe(deadline)]
///     PaymentDue(PaymentDeadline),
/// }
/// ```
///
/// # What it writes
///
/// Alongside the `SagaSubscribe` impl it declares `{Enum}Bindings` — the
/// binding typestate carrying one slot per declared external source — and the
/// slot transitions over it.  That struct has to be generated in the declaring
/// crate: the transition trait is foreign there, so the orphan rule rules out
/// expressing the typestate as a tuple of markers.
///
/// # What it refuses
///
/// A struct or union (an alphabet is a choice between inputs), a generic enum (a
/// declared source is resolved to one event type at declaration time), a variant
/// naming other than exactly one input type, more than one
/// `#[subscribe(deadline)]` variant (a saga has one clock), no external source at
/// all (there would be nothing to subscribe to, and "spawning with no
/// subscription is a compile error" would stop holding), and two variants naming
/// the same event type (they could not have a cursor each).
#[proc_macro_derive(SagaSubscribe, attributes(subscribe))]
pub fn derive_saga_subscribe(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    subscribe::expand(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
