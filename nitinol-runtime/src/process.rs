//! Defining, starting and talking to processes.
//!
//! A process is defined by a type that implements [`Process`], plus one
//! [`Receive<M>`](Receive) for each message type `M` it handles. Start it by
//! passing its [`Props`] to [`ProcessSystem::spawn`](crate::ProcessSystem::spawn),
//! then send it messages through the [`ProcessProxy`] that is returned. See
//! [Getting started](crate#getting-started) for a longer walkthrough.
//!
//! The main types in this module:
//!
//! - [`Process`]: the state of a process and its lifecycle hooks.
//! - [`Receive`]: the handler for one message type.
//! - [`ProcessContext`]: what a handler or hook can do with its own process.
//! - [`ProcessProxy`]: a typed handle to a running process.
//! - [`AnyProxy`]: a handle whose process type is not known, as returned by
//!   lookups.
//! - [`Props`]: how to start a process.
//! - [`Failure`]: what a process declares with
//!   [`ProcessContext::fail`] when it cannot go on as it is.
//! - [`SupervisionStrategy`]: what happens when a process declares a
//!   [`Failure`].
//! - [`Terminated`]: the notice a watcher receives when a process ends.
//! - [`Stream`], [`StreamProps`] and [`Subscriber`]: publish/subscribe.
//! - [`DeadLetter`]: a message that could not be delivered.

mod context;
mod dead_letter;
mod driver;
mod failure;
mod finalize;
mod lifecycle;
mod message;
mod pid_set;
mod props;
mod proxy;
mod registry;
mod resident;
mod signal;
pub(crate) mod spawn;
pub(crate) mod spawnable;
mod stream;
mod subscriber;
pub(crate) mod supervision;
pub(crate) mod task;
pub(crate) mod watch;
mod wiring;

pub use self::{
    context::ProcessContext,
    dead_letter::{DeadLetter, SuppressDeadLetterLog},
    driver::{Combine, DefaultDriver, Driver, PipeDriver, PipeHandle, PipePanic, ProcessWaker},
    failure::Failure,
    message::*,
    pid_set::PidSet,
    props::*,
    proxy::*,
    resident::Resident,
    stream::{Stream, StreamProps},
    subscriber::{Subscriber, SubscriberContext},
    watch::{FailedAt, ProcessState, Terminated, TerminatedReason},
};

pub use crate::error::BoxError;

pub(crate) use self::dead_letter::{DeadLetterProcess, DeadLetterProxy, Flush};
pub(crate) use self::registry::*;
pub(crate) use self::resident::ResidentTable;

use std::future::Future;

/// The state of a process.
///
/// Each spawned process runs on its own Tokio task and handles its messages
/// one at a time. The lifecycle hooks `on_start`, `on_stop` and
/// `on_terminated` do nothing unless overridden.
///
/// A panic in a hook or a handler is the death of the process. Its watchers
/// receive [`Terminated`] with [`TerminatedReason::Poisoned`], `on_stop` is
/// not called, the processes it spawned as children are stopped, and no
/// [`SupervisionStrategy`] restarts it.
///
/// Each process runs inside a `process` tracing span, with the field `pid` and,
/// for a named process, `name`, so a tracing event emitted in a handler is tied
/// to its process. The context of a panic (its location, its backtrace) is
/// known only to the panic hook: a hook that records the panic as a tracing
/// event, as `tracing-panic` does, emits that event inside the span too. The
/// runtime does not set a panic hook.
#[allow(unused_variables)]
pub trait Process: 'static + Sync + Send {
    /// Called when the process starts and again after each restart, before it
    /// handles any message. Returns nothing.
    fn on_start(&mut self, ctx: &mut ProcessContext<Self>) -> impl Future<Output = ()> + Send
    where
        Self: Sized,
    {
        async {}
    }
    /// Called when the process stops, and before each restart. Not called when
    /// the process is poisoned. Returns nothing.
    ///
    /// When the process stops (not on a restart), its mailbox is already
    /// closed as `on_stop` runs, so a message sent to the process itself goes
    /// to the dead letters.
    fn on_stop(&mut self, ctx: &mut ProcessContext<Self>) -> impl Future<Output = ()> + Send
    where
        Self: Sized,
    {
        async {}
    }
    /// Called with a [`Terminated`] notice when a process this process watches
    /// ends. Returns nothing.
    fn on_terminated(
        &mut self,
        terminated: Terminated,
        ctx: &mut ProcessContext<Self>,
    ) -> impl Future<Output = ()> + Send
    where
        Self: Sized,
    {
        async {}
    }
}

/// The handler for messages of type `M`.
///
/// `Response` is the reply that [`ProcessProxy::ask`] returns, and `Error` is
/// the reply when the request does not succeed. Either way the process goes on
/// to its next message: an `Err` does not reach the process's
/// [`SupervisionStrategy`]. A handler that finds the process itself cannot go
/// on declares a [`Failure`] with [`ProcessContext::fail`].
pub trait Receive<M>: Process {
    /// The reply to a message of type `M`.
    type Response: 'static + Send;
    /// The error a handler for `M` returns.
    ///
    /// It is an answer to the caller of an `ask`, who receives it as
    /// [`AskError::Handler`](crate::error::AskError::Handler) and decides what
    /// to do next: the domain's verdict on one request, such as a failed
    /// validation or a missing entity. It says nothing about the process, which
    /// handles its next message as usual; a `tell` drops it. The process's own
    /// ability to go on is declared to its supervisor with a [`Failure`]
    /// instead.
    type Error: std::error::Error + Send + Sync + 'static;
    /// Called for each message of type `M` the process receives. Returns the
    /// reply, or an error that goes to the caller as the reply.
    fn recv(
        &mut self,
        msg: M,
        ctx: &mut ProcessContext<Self>,
    ) -> impl Future<Output = Result<Self::Response, Self::Error>> + Send
    where
        Self: Sized;
}
