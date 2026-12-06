use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;

use async_trait::async_trait;
use nitinol_contract::Event;
use nitinol_persistence::envelope::decode_event;
use nitinol_persistence::{EventType, LoadedEvent, MaterializedPath};

use crate::error::CodecError;
use crate::projection::context::ProjectionContext;
use crate::projection::projector::Projector;

/// Type-erased event dispatch entry used during catch-up.
///
/// Each registered event type produces one `EventTypeHandler`.  The handler
/// reads a row of the event store back as its event type — checking the
/// content type and revision the row states before decoding it — and delegates
/// to the corresponding `Projector<E, Tx>::project` implementation.
#[async_trait]
pub(crate) trait EventTypeHandler<P, Tx>: Send + Sync
where
    P: Send + Sync,
    Tx: Send,
{
    fn event_type(&self) -> EventType;

    async fn handle(
        &self,
        projector: &mut P,
        row: LoadedEvent,
        ctx: &mut ProjectionContext<'_, Tx>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}

/// A projection's handlers, keyed by the path each one's event type is
/// written down as: a loaded row is dispatched by looking its path up here.
pub(crate) type HandlerTable<P, Tx> = HashMap<MaterializedPath, Arc<dyn EventTypeHandler<P, Tx>>>;

/// The table of `handlers`, built once for a projection.
///
/// A type subscribed twice keeps the handler it was first subscribed with, as
/// a search through the handlers in subscription order would find.
pub(crate) fn handler_table<P, Tx>(
    handlers: Vec<Arc<dyn EventTypeHandler<P, Tx>>>,
) -> HandlerTable<P, Tx>
where
    P: Send + Sync,
    Tx: Send,
{
    let mut table = HandlerTable::with_capacity(handlers.len());
    for handler in handlers {
        table
            .entry(handler.event_type().to_path())
            .or_insert(handler);
    }
    table
}

pub(crate) struct ConcreteHandler<P, E> {
    pub _phantom: PhantomData<(P, E)>,
}

#[async_trait]
impl<P, E, Tx> EventTypeHandler<P, Tx> for ConcreteHandler<P, E>
where
    P: Projector<E, Tx> + Send + Sync + 'static,
    E: Event,
    Tx: Send + 'static,
{
    fn event_type(&self) -> EventType {
        E::EVENT_TYPE
    }

    async fn handle(
        &self,
        projector: &mut P,
        row: LoadedEvent,
        ctx: &mut ProjectionContext<'_, Tx>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let event = decode_event::<E>(&row).map_err(|e| {
            Box::new(CodecError::Row(e)) as Box<dyn std::error::Error + Send + Sync>
        })?;
        projector
            .project(event, ctx)
            .await
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
    }
}
