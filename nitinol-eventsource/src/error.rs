//! Errors returned by aggregate references and codecs.

use nitinol_persistence::error::{AppendError, LoadError, SnapshotError};

/// Error produced when decoding a [`crate::SystemEvent`] payload fails.
///
/// The underlying serializer (prost) is wrapped behind `Box<dyn Error>` so the
/// framework's choice of wire format does not leak into the public surface.
#[doc(hidden)]
#[derive(Debug, thiserror::Error)]
#[error("system event decode failed: {0}")]
pub struct SystemEventDecodeError(Box<dyn std::error::Error + Send + Sync>);

impl SystemEventDecodeError {
    #[doc(hidden)]
    pub fn new(source: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self(Box::new(source))
    }
}

/// Error produced when the codec a domain type named fails.
///
/// The codec's own error is boxed rather than surfaced, so a domain's choice of
/// wire format does not become part of the framework's error family.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    /// The codec could not encode the value.
    #[error("encode error: {0}")]
    Encode(Box<dyn std::error::Error + Send + Sync>),
    /// The codec could not decode the payload.
    #[error("decode error: {0}")]
    Decode(Box<dyn std::error::Error + Send + Sync>),
    /// A stored row could not be read back as the type that reads it.
    ///
    /// The row's own classification is kept: a row of another content type or
    /// of another revision is told apart from one whose bytes its codec could
    /// not read, and each names the row it is about.
    #[error("stored row could not be read: {0}")]
    Row(LoadError),
}

/// Error produced while writing the facts of an accepted decision to the stream.
///
/// A decision that reached this point was accepted, so nothing here is a verdict
/// on the command: these are failures of the machinery that was supposed to
/// record it (L-6).
#[derive(Debug, thiserror::Error)]
pub enum PersistError {
    /// The codec could not encode one of the events.
    #[error("codec error: {0}")]
    Codec(#[from] CodecError),
    /// The event store did not take the append.
    #[error("event store append failed: {0}")]
    Append(nitinol_persistence::error::AppendError),
}

/// Whether re-issuing a failed dispatch can plausibly reach a different outcome.
///
/// A reference outlives the activation it was pointing at, so a caller has to be
/// able to tell "this command was refused" from "this command never reached an
/// aggregate that could judge it" — and to tell them apart from the type rather
/// than from an error message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retryability {
    /// The failure describes the circumstances of the dispatch, not the command.
    ///
    /// Nothing was decided about the command itself, so re-issuing it — against
    /// whichever activation the reference resolves next — may well succeed.
    Transient,
    /// The failure is a verdict on this command against this state.
    ///
    /// Re-issuing it reproduces the verdict; only a different command, or a
    /// state that has since moved, changes the answer.
    Permanent,
}

/// Why a reference could not activate its aggregate at all: the aggregate
/// recovers from its newest snapshot, and the deployment it was resolved on
/// holds no snapshot slot.
///
/// On a system whose store type is known this is a compile error at the
/// wiring. It reaches the caller as a value only through a
/// [`ContingentSystem`](crate::system::ContingentSystem), where the slot is
/// carried as a value. The
/// deployment does not grow a slot later, so every dispatch through such a
/// reference answers with this, and none of them activates anything or replays
/// the stream in place of the missing snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the aggregate recovers from its newest snapshot, and the deployment's store holds no snapshot slot"
)]
pub struct MissingSnapshotSlot;

/// Error returned by `AggregateProxy::ask`.
#[derive(Debug, thiserror::Error)]
pub enum AskError<R: std::error::Error + Send + Sync + 'static> {
    /// The decider refused the command.
    #[error("command rejected: {0}")]
    Rejection(R),
    /// A creation collided with an aggregate that already exists (L-7).
    ///
    /// No decision was reached — the facts never landed — so there is no output
    /// to hand back, and the interpreter does not invent one.  Whether a
    /// redelivered creation is a success, a duplicate or a conflict is the
    /// caller's judgement to make, not this layer's.
    #[error("the aggregate has already been created")]
    AlreadyCreated,
    /// The facts of the accepted decision could not be written to the stream.
    #[error("persisting the accepted decision failed: {0}")]
    Persist(PersistError),
    /// No answer to the command came back from an activation.
    #[error("process send error: {0}")]
    Send(nitinol_runtime::error::SendError),
    /// The aggregate could not be activated, so the command reached nothing.
    #[error("the aggregate could not be activated: {0}")]
    Activation(MissingSnapshotSlot),
}

impl<R> AskError<R>
where
    R: std::error::Error + Send + Sync + 'static,
{
    /// Whether re-issuing the command is worth attempting.
    pub fn retryability(&self) -> Retryability {
        match self {
            // The decider looked at the command and refused it.
            AskError::Rejection(_) => Retryability::Permanent,
            // An aggregate that exists will still exist on the next attempt, so
            // the same creation collides with the same first write again.
            AskError::AlreadyCreated => Retryability::Permanent,
            // The command never reached an activation, or reached one that was
            // stopping — including one stopped by a conflict of its own.
            AskError::Send(_) => Retryability::Transient,
            AskError::Persist(e) => e.retryability(),
            // The deployment lacks what the aggregate's recovery needs, and
            // re-resolving reaches the same deployment.
            AskError::Activation(_) => Retryability::Permanent,
        }
    }
}

impl PersistError {
    /// Whether the failure was about the machinery the append ran through,
    /// rather than about the facts it carried.
    fn retryability(&self) -> Retryability {
        match self {
            // Losing the sequence means another writer took it; a re-resolved
            // activation replays past it and can carry the command.
            Self::Append(AppendError::SequenceConflict(_)) => Retryability::Transient,
            // The store failed to answer.  Nothing was committed, and the fault
            // is the store's rather than the command's.
            Self::Append(AppendError::Backend(_)) => Retryability::Transient,
            // Encoding this event is deterministic: it fails again, identically.
            Self::Codec(_) => Retryability::Permanent,
        }
    }
}

/// Error returned by `AggregateProxy::tell`.
#[derive(Debug, thiserror::Error)]
pub enum TellError {
    /// The command could not be delivered to the activation's mailbox.
    #[error("process send error: {0}")]
    Send(#[from] nitinol_runtime::error::SendError),
    /// The aggregate could not be activated, so the command was not accepted
    /// for delivery.
    #[error("the aggregate could not be activated: {0}")]
    Activation(MissingSnapshotSlot),
}

impl TellError {
    /// Whether re-telling the command is worth attempting.
    ///
    /// The same reading [`AskError::retryability`] gives the failures the two
    /// share.
    pub fn retryability(&self) -> Retryability {
        match self {
            TellError::Send(_) => Retryability::Transient,
            TellError::Activation(_) => Retryability::Permanent,
        }
    }
}

/// Error returned by `AggregateProxy::exec`.
#[derive(Debug, thiserror::Error)]
pub enum ExecError<E: std::error::Error + Send + Sync + 'static> {
    /// The query itself returned an error.
    #[error("domain error: {0}")]
    Domain(E),
    /// No answer to the query came back from an activation.
    #[error("process send error: {0}")]
    Send(nitinol_runtime::error::SendError),
    /// The aggregate could not be activated, so there is no state to ask.
    #[error("the aggregate could not be activated: {0}")]
    Activation(MissingSnapshotSlot),
}

/// Error returned by `AggregateProxy::snapshot`.
///
/// Only [`Encode`](Self::Encode) and [`Activation`](Self::Activation) say that
/// nothing was handed to the persistor: the aggregate is activated and its
/// snapshot encoded before it is saved. The other variants report what the
/// caller was told, not what the store holds.
#[derive(Debug, thiserror::Error)]
pub enum SnapshotSaveError {
    /// The codec the aggregate names could not write its captured state.
    /// Nothing was handed to the persistor.
    #[error("encoding the snapshot failed: {0}")]
    Encode(CodecError),
    /// The system's snapshot persistor reported an error while saving the
    /// snapshot. What the store holds after that is the store's to say.
    #[error("saving the snapshot failed: {0}")]
    Persist(SnapshotError),
    /// No answer to the snapshot request came back from an activation.
    #[error("process send error: {0}")]
    Send(nitinol_runtime::error::SendError),
    /// The aggregate could not be activated, so there is no state to capture.
    /// Nothing was handed to the persistor.
    #[error("the aggregate could not be activated: {0}")]
    Activation(MissingSnapshotSlot),
}

/// Internal error produced by `AggregateProcess::recv` for snapshot requests.
///
/// Carried to the caller as [`SnapshotSaveError`] by the `From` below.
#[derive(Debug, thiserror::Error)]
pub enum SnapshotHandlerError {
    /// The codec could not write the captured state.
    #[error("encode: {0}")]
    Encode(CodecError),
    /// The snapshot persistor reported an error while saving the snapshot.
    #[error("persist: {0}")]
    Persist(SnapshotError),
}

/// Internal error produced by `AggregateProcess::recv` for command messages.
///
/// Carried to the caller as [`AskError`], variant for variant, by the `From`
/// below; the failures the reference boundary can observe itself are the ones
/// that conversion adds.
#[derive(Debug, thiserror::Error)]
pub enum AskHandlerError<R: std::error::Error + Send + Sync + 'static> {
    /// The decider refused the command.
    #[error("rejection: {0}")]
    Rejection(R),
    /// A creation collided with an aggregate that already exists.
    #[error("the aggregate has already been created")]
    AlreadyCreated,
    /// The facts of the accepted decision could not be written to the stream.
    #[error("persist: {0}")]
    Persist(PersistError),
}

/// Internal error produced by `AggregateProcess::recv` for query messages.
///
/// Carried to the caller as [`ExecError`] by the `From` below.
#[derive(Debug, thiserror::Error)]
pub enum ExecHandlerError<E: std::error::Error + Send + Sync + 'static> {
    /// The query itself returned an error.
    #[error("domain error: {0}")]
    Domain(E),
}

/// What an activation's answer to a command becomes at the reference boundary.
///
/// The handler's verdict keeps its meaning, and every way the dispatch could
/// fail to arrive collapses to [`AskError::Send`]: nothing was decided, because
/// the command reached no aggregate that could judge it. Which way it failed to
/// arrive is the runtime's to report; what this layer says is only that no
/// verdict exists.
impl<R> From<nitinol_runtime::error::AskError<AskHandlerError<R>>> for AskError<R>
where
    R: std::error::Error + Send + Sync + 'static,
{
    fn from(e: nitinol_runtime::error::AskError<AskHandlerError<R>>) -> Self {
        match e {
            nitinol_runtime::error::AskError::Handler(h) => match h {
                AskHandlerError::Rejection(r) => AskError::Rejection(r),
                AskHandlerError::AlreadyCreated => AskError::AlreadyCreated,
                AskHandlerError::Persist(e) => AskError::Persist(e),
            },
            nitinol_runtime::error::AskError::DeadLetter { .. }
            | nitinol_runtime::error::AskError::ReplyDropped
            | nitinol_runtime::error::AskError::Timeout { .. } => {
                AskError::Send(nitinol_runtime::error::SendError)
            }
        }
    }
}

/// What an activation's answer to a query becomes at the reference boundary.
///
/// The query surface's counterpart of the conversion above, and the same
/// reading of an undelivered dispatch.
impl<E> From<nitinol_runtime::error::AskError<ExecHandlerError<E>>> for ExecError<E>
where
    E: std::error::Error + Send + Sync + 'static,
{
    fn from(e: nitinol_runtime::error::AskError<ExecHandlerError<E>>) -> Self {
        match e {
            nitinol_runtime::error::AskError::Handler(h) => match h {
                ExecHandlerError::Domain(e) => ExecError::Domain(e),
            },
            nitinol_runtime::error::AskError::DeadLetter { .. }
            | nitinol_runtime::error::AskError::ReplyDropped
            | nitinol_runtime::error::AskError::Timeout { .. } => {
                ExecError::Send(nitinol_runtime::error::SendError)
            }
        }
    }
}

/// What an activation's answer to a snapshot request becomes at the reference
/// boundary.
///
/// The same reading of an undelivered dispatch as the conversions above.
impl From<nitinol_runtime::error::AskError<SnapshotHandlerError>> for SnapshotSaveError {
    fn from(e: nitinol_runtime::error::AskError<SnapshotHandlerError>) -> Self {
        match e {
            nitinol_runtime::error::AskError::Handler(h) => match h {
                SnapshotHandlerError::Encode(e) => SnapshotSaveError::Encode(e),
                SnapshotHandlerError::Persist(e) => SnapshotSaveError::Persist(e),
            },
            nitinol_runtime::error::AskError::DeadLetter { .. }
            | nitinol_runtime::error::AskError::ReplyDropped
            | nitinol_runtime::error::AskError::Timeout { .. } => {
                SnapshotSaveError::Send(nitinol_runtime::error::SendError)
            }
        }
    }
}

/// Internal error produced by `ProjectorProcess::recv` when no event of a
/// batch settled.
///
/// Returning this error value from the handler is how the projector's poller
/// (via `ask()`) is told not to advance the subscription cursor at all: a batch
/// the projector could not apply any of is redelivered from its first event on
/// the next poll rather than overtaken by the events behind it and lost. A
/// batch that settled part-way is answered with how far it got instead.  The
/// cause is already reported by the delivery engine at the stage that failed,
/// so this type carries no payload of its own.
#[derive(Debug, thiserror::Error)]
#[error("event application did not settle; the event must not be treated as processed")]
pub struct ProjectionNotSettled;
