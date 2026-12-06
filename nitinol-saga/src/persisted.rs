use std::collections::HashMap;
use std::sync::LazyLock;

use nitinol_eventsource::{Event, SystemEvent, SystemEventDecodeError};
use nitinol_persistence::envelope::{decode_event, verify};
use nitinol_persistence::error::LoadError;
use nitinol_persistence::{LoadedEvent, MaterializedPath, RESERVED_NAMESPACE};

use crate::consumed::ConsumedPositionEvent;
use crate::lifecycle::LifecycleEvent;
use crate::scheduler::ScheduleEvent;

/// What one row of a saga's own stream is, read back as the content its
/// declaration names.
///
/// Four kinds and no more: a domain event — the catch-all — plus the three
/// facts the framework declares for itself.
pub(crate) enum SagaPersisted<E> {
    Domain(E),
    Schedule(ScheduleEvent),
    /// The position of an upstream record this saga has consumed, committed by
    /// the append that closes out the input's interpretation — see
    /// [`crate::consumed`] for what that means when one `handle` call reaches
    /// the store as more than one atomic append.
    Consumed(ConsumedPositionEvent),
    /// A fact about the saga instance's own life — so far only that it ended.
    Lifecycle(LifecycleEvent),
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SagaPersistedDecodeError {
    #[error("schedule fact decode failed: {0}")]
    Schedule(SystemEventDecodeError),
    #[error("consumed fact decode failed: {0}")]
    Consumed(SystemEventDecodeError),
    #[error("lifecycle fact decode failed: {0}")]
    Lifecycle(SystemEventDecodeError),
    /// A framework record's row stating a content type or revision other than
    /// the ones its declaration writes, refused before its payload is decoded.
    #[error("framework record refused: {0}")]
    Envelope(LoadError),
    /// A domain event's row that could not be read back as the saga's event:
    /// another content type, another revision, or bytes its codec cannot read.
    #[error("domain event could not be read: {0}")]
    Domain(LoadError),
    /// A row inside the framework's own namespace that no declaration of this
    /// version owns — a record written by an earlier version, or by a later
    /// one.  Either way the stream cannot be read, and reporting it as a
    /// domain event would hand framework bookkeeping to the saga's codec.
    #[error(
        "`{0}` is inside the framework's reserved namespace and belongs to no \
         declaration this version owns; the stream is corrupted or was written \
         by another version"
    )]
    UnknownReservedRecord(MaterializedPath),
}

/// Which of the framework's own records a row of a saga's stream is.
#[derive(Clone, Copy)]
enum Record {
    Schedule,
    Consumed,
    Lifecycle,
}

/// The framework's records, keyed by the path each is written down as. A
/// framework record added later is a row added here.
static RECORDS: LazyLock<HashMap<MaterializedPath, Record>> = LazyLock::new(|| {
    HashMap::from([
        (ScheduleEvent::EVENT_TYPE.to_path(), Record::Schedule),
        (
            ConsumedPositionEvent::EVENT_TYPE.to_path(),
            Record::Consumed,
        ),
        (LifecycleEvent::EVENT_TYPE.to_path(), Record::Lifecycle),
    ])
});

/// The root of the framework's reserved namespace, as a path.
static RESERVED_ROOT: LazyLock<MaterializedPath> = LazyLock::new(|| {
    RESERVED_NAMESPACE
        .parse()
        .expect("the reserved namespace is a one-segment path")
});

impl<E: Event> SagaPersisted<E> {
    /// Read a stored row back as the content its declaration names.
    ///
    /// The three framework declarations
    /// (`nitinol.saga.{schedule,consumed,lifecycle}`) are looked up by the whole
    /// path a row carries, so a row is at most one of them.  Every path
    /// *outside* the reserved namespace belongs to the
    /// domain and is handed to the user's own codec untouched — that catch-all
    /// is what keeps the envelope transparent to event types this crate never
    /// declared.
    ///
    /// A path *inside* the reserved namespace that matches none of the three is
    /// refused rather than sent down the catch-all.  The judgement is about the
    /// namespace, not about a list of names that once existed: a 0.4 outbox
    /// marker and a record from a later version are the same situation, and a
    /// marker's bytes may well decode cleanly as a domain event, so a
    /// payload-only judgement would fold framework bookkeeping into the saga's
    /// state.
    ///
    /// Before any payload is decoded, the content type and revision the row
    /// states are checked against the declaration that reads it — the
    /// framework record's own, or the saga event's.
    pub(crate) fn classify(row: &LoadedEvent) -> Result<Self, SagaPersistedDecodeError> {
        match RECORDS.get(&row.event_type) {
            Some(Record::Schedule) => framework_record(row, SagaPersistedDecodeError::Schedule)
                .map(SagaPersisted::Schedule),
            Some(Record::Consumed) => framework_record(row, SagaPersistedDecodeError::Consumed)
                .map(SagaPersisted::Consumed),
            Some(Record::Lifecycle) => framework_record(row, SagaPersistedDecodeError::Lifecycle)
                .map(SagaPersisted::Lifecycle),
            None if row.event_type.is_within(&RESERVED_ROOT) => Err(
                SagaPersistedDecodeError::UnknownReservedRecord(row.event_type.clone()),
            ),
            None => decode_event::<E>(row)
                .map(SagaPersisted::Domain)
                .map_err(SagaPersistedDecodeError::Domain),
        }
    }
}

/// Read `row` back as the framework record `R`, once it states the content
/// type and revision `R` declares; a payload `R` cannot read is reported by
/// `decode_failed`, which names the record.
///
/// Every reader of a framework record's row goes through here, so each
/// checks the row's envelope the same way before decoding it.
pub(crate) fn framework_record<R: SystemEvent>(
    row: &LoadedEvent,
    decode_failed: fn(SystemEventDecodeError) -> SagaPersistedDecodeError,
) -> Result<R, SagaPersistedDecodeError> {
    verify(row, R::CONTENT_TYPE, R::REVISION).map_err(SagaPersistedDecodeError::Envelope)?;
    R::decode(&row.payload).map_err(decode_failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use nitinol_eventsource::codec::{Codec, Format, MediaType};
    use nitinol_persistence::__private::reserved_family;
    use nitinol_persistence::{AggregateId, EventType, Family, TypeName};
    use serde::{Deserialize, Serialize};

    use crate::consumed::PositionSource;
    use crate::id::SagaId;
    use crate::scheduler::{ScheduleToken, TimerName};

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct DomainEvt {
        note: String,
    }

    struct JsonCodec;

    impl Format for JsonCodec {
        const CONTENT_TYPE: MediaType = MediaType::new("application/json");
    }

    impl<E: Serialize + for<'de> Deserialize<'de> + 'static> Codec<E> for JsonCodec {
        type Error = serde_json::Error;

        fn encode(event: &E) -> Result<Bytes, Self::Error> {
            serde_json::to_vec(event).map(Bytes::from)
        }

        fn decode(payload: &[u8]) -> Result<E, Self::Error> {
            serde_json::from_slice(payload)
        }
    }

    impl Event for DomainEvt {
        const EVENT_TYPE: EventType =
            EventType::new(Family::new("persisted_unit_test"), TypeName::new("Domain"));

        type Codec = JsonCodec;
    }

    /// A row of `event_type` stating `content_type` and `revision`.
    fn row(
        event_type: MaterializedPath,
        content_type: MediaType,
        revision: u32,
        payload: &[u8],
    ) -> LoadedEvent {
        LoadedEvent {
            stream_key: "saga-stream".to_owned(),
            sequence: 1,
            global_sequence: 1,
            event_type,
            content_type: content_type.as_str().to_owned(),
            revision,
            payload: Bytes::copy_from_slice(payload),
            occurred_at: jiff::Timestamp::UNIX_EPOCH,
        }
    }

    /// A row at `event_type` stating what the framework record `R` declares.
    fn record_row<R: SystemEvent>(event_type: MaterializedPath, payload: &[u8]) -> LoadedEvent {
        row(event_type, R::CONTENT_TYPE, R::REVISION, payload)
    }

    /// A row at `event_type` stating what `DomainEvt` declares.
    fn domain_row(event_type: MaterializedPath, payload: &[u8]) -> LoadedEvent {
        row(
            event_type,
            JsonCodec::CONTENT_TYPE,
            DomainEvt::REVISION,
            payload,
        )
    }

    #[test]
    fn a_domain_path_classifies_as_domain_and_round_trips() {
        let event = DomainEvt {
            note: "hello".to_owned(),
        };
        let payload = <JsonCodec as Codec<DomainEvt>>::encode(&event).expect("encode");

        match SagaPersisted::<DomainEvt>::classify(&domain_row(
            DomainEvt::EVENT_TYPE.to_path(),
            &payload,
        )) {
            Ok(SagaPersisted::Domain(decoded)) => assert_eq!(decoded, event),
            _ => panic!("a path outside the reserved namespace must classify as Domain"),
        }
    }

    #[test]
    fn schedule_path_classifies_as_schedule_never_domain() {
        let marker = ScheduleEvent::Fired {
            token: ScheduleToken {
                saga_id: SagaId::new("saga-1"),
                name: TimerName::new("reminder"),
            },
            fired_at_unix_millis: 1_700_000_000_000,
        };

        match SagaPersisted::<DomainEvt>::classify(&record_row::<ScheduleEvent>(
            ScheduleEvent::EVENT_TYPE.to_path(),
            &marker.encode(),
        )) {
            Ok(SagaPersisted::Schedule(ScheduleEvent::Fired { token, .. })) => {
                assert_eq!(token.name, TimerName::new("reminder"));
            }
            _ => panic!("a schedule path must classify as Schedule"),
        }
    }

    #[test]
    fn lifecycle_path_classifies_as_lifecycle_never_domain() {
        match SagaPersisted::<DomainEvt>::classify(&record_row::<LifecycleEvent>(
            LifecycleEvent::EVENT_TYPE.to_path(),
            &LifecycleEvent::Ended.encode(),
        )) {
            Ok(SagaPersisted::Lifecycle(LifecycleEvent::Ended)) => {}
            _ => panic!("a lifecycle path must classify as Lifecycle"),
        }
    }

    /// A position is the framework's own bookkeeping, so it must never reach
    /// the user's codec — and never be handed back as a domain event for
    /// `Saga::apply` to fold into the saga's state.
    #[test]
    fn consumed_path_classifies_as_a_position_never_domain() {
        let position = ConsumedPositionEvent {
            source: AggregateId::new("order-stream"),
            source_event_type: PositionSource::of(DomainEvt::EVENT_TYPE),
            sequence: 7,
        };

        match SagaPersisted::<DomainEvt>::classify(&record_row::<ConsumedPositionEvent>(
            ConsumedPositionEvent::EVENT_TYPE.to_path(),
            &position.encode(),
        )) {
            Ok(SagaPersisted::Consumed(read)) => {
                assert_eq!(read.source.as_str(), "order-stream");
                assert_eq!(read.sequence, 7);
            }
            _ => panic!("a consumed path must classify as Consumed"),
        }
    }

    /// A reserved path no declaration owns is refused on the strength of its
    /// identity, with bytes that *would* decode as a domain event — so a
    /// catch-all that judged only the payload is ruled out here, not just in
    /// the integration test that observes the refused load.
    #[test]
    fn an_unknown_reserved_path_is_refused_rather_than_read_as_domain() {
        let released = EventType::new(reserved_family("nitinol.saga"), TypeName::new("outbox"));
        let decodes_as_domain = <JsonCodec as Codec<DomainEvt>>::encode(&DomainEvt {
            note: "disguised".to_owned(),
        })
        .expect("encode");

        match SagaPersisted::<DomainEvt>::classify(&domain_row(
            released.to_path(),
            &decodes_as_domain,
        )) {
            Err(SagaPersistedDecodeError::UnknownReservedRecord(reported)) => {
                assert_eq!(reported, released.to_path())
            }
            _ => panic!(
                "a reserved path this version declares nothing for must be refused, \
                 however readable its bytes happen to be"
            ),
        }
    }

    /// The refusal is a judgement about the namespace rather than a list of
    /// names that once existed, so a reserved path this crate has never written
    /// is refused on the same grounds.
    #[test]
    fn an_unheard_of_reserved_path_is_refused_on_the_same_grounds() {
        let unheard_of = EventType::new(
            reserved_family("nitinol.saga"),
            TypeName::new("from_a_later_version"),
        );

        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&domain_row(unheard_of.to_path(), &[])),
            Err(SagaPersistedDecodeError::UnknownReservedRecord(_))
        ));
    }

    #[test]
    fn undecodable_consumed_payload_surfaces_a_consumed_decode_error() {
        match SagaPersisted::<DomainEvt>::classify(&record_row::<ConsumedPositionEvent>(
            ConsumedPositionEvent::EVENT_TYPE.to_path(),
            &[],
        )) {
            Err(SagaPersistedDecodeError::Consumed(_)) => {}
            _ => panic!(
                "a position with no oneof kind must surface a Consumed decode error, \
                 so the load is refused instead of reading it as a position of its own"
            ),
        }
    }

    #[test]
    fn undecodable_schedule_payload_surfaces_a_schedule_decode_error() {
        match SagaPersisted::<DomainEvt>::classify(&record_row::<ScheduleEvent>(
            ScheduleEvent::EVENT_TYPE.to_path(),
            &[],
        )) {
            Err(SagaPersistedDecodeError::Schedule(_)) => {}
            _ => panic!("a schedule fact with no oneof kind must surface a Schedule decode error"),
        }
    }

    #[test]
    fn undecodable_lifecycle_payload_surfaces_a_lifecycle_decode_error() {
        match SagaPersisted::<DomainEvt>::classify(&record_row::<LifecycleEvent>(
            LifecycleEvent::EVENT_TYPE.to_path(),
            &[],
        )) {
            Err(SagaPersistedDecodeError::Lifecycle(_)) => {}
            _ => {
                panic!("a lifecycle fact with no oneof kind must surface a Lifecycle decode error")
            }
        }
    }

    #[test]
    fn undecodable_domain_payload_surfaces_a_domain_decode_error() {
        match SagaPersisted::<DomainEvt>::classify(&domain_row(
            DomainEvt::EVENT_TYPE.to_path(),
            b"not json",
        )) {
            Err(SagaPersistedDecodeError::Domain(_)) => {}
            _ => panic!("a bad domain payload must surface a Domain decode error"),
        }
    }

    /// A content type the framework records are not written in, so a row
    /// stating it is of another format whatever its bytes are.
    const OTHER_FORMAT: MediaType = MediaType::new("application/json");

    /// Each framework record's row is checked against that record's own
    /// declaration before its bytes are decoded: a row whose payload the record
    /// reads cleanly is still refused when it states another content type or
    /// another revision.
    #[test]
    fn a_framework_record_stating_another_envelope_is_refused_before_decoding() {
        let schedule = ScheduleEvent::Fired {
            token: ScheduleToken {
                saga_id: SagaId::new("saga-1"),
                name: TimerName::new("reminder"),
            },
            fired_at_unix_millis: 1_700_000_000_000,
        };
        let consumed = ConsumedPositionEvent {
            source: AggregateId::new("order-stream"),
            source_event_type: PositionSource::of(DomainEvt::EVENT_TYPE),
            sequence: 7,
        };
        let records = [
            (
                ScheduleEvent::EVENT_TYPE.to_path(),
                ScheduleEvent::CONTENT_TYPE,
                ScheduleEvent::REVISION,
                schedule.encode(),
            ),
            (
                ConsumedPositionEvent::EVENT_TYPE.to_path(),
                ConsumedPositionEvent::CONTENT_TYPE,
                ConsumedPositionEvent::REVISION,
                consumed.encode(),
            ),
            (
                LifecycleEvent::EVENT_TYPE.to_path(),
                LifecycleEvent::CONTENT_TYPE,
                LifecycleEvent::REVISION,
                LifecycleEvent::Ended.encode(),
            ),
        ];

        for (path, content_type, revision, payload) in records {
            match SagaPersisted::<DomainEvt>::classify(&row(
                path.clone(),
                OTHER_FORMAT,
                revision,
                &payload,
            )) {
                Err(SagaPersistedDecodeError::Envelope(LoadError::ContentTypeMismatch {
                    stored,
                    expected,
                    ..
                })) => assert_eq!(
                    (stored.as_str(), expected),
                    (OTHER_FORMAT.as_str(), content_type),
                    "`{path}` names both content types"
                ),
                _ => panic!("a `{path}` row of another content type must be refused"),
            }

            match SagaPersisted::<DomainEvt>::classify(&row(
                path.clone(),
                content_type,
                revision + 1,
                &payload,
            )) {
                Err(SagaPersistedDecodeError::Envelope(LoadError::UnsupportedRevision {
                    stored,
                    supported,
                    ..
                })) => assert_eq!(
                    (stored, supported),
                    (revision + 1, revision),
                    "`{path}` names both revisions"
                ),
                _ => panic!("a `{path}` row of a newer revision must be refused"),
            }
        }
    }

    /// A domain row is checked against the saga event's declaration: a payload
    /// its codec reads cleanly is still refused when the row states another
    /// content type or another revision.
    #[test]
    fn a_domain_row_stating_another_envelope_is_refused_before_decoding() {
        let payload = <JsonCodec as Codec<DomainEvt>>::encode(&DomainEvt {
            note: "readable".to_owned(),
        })
        .expect("encode");
        let path = DomainEvt::EVENT_TYPE.to_path();

        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&row(
                path.clone(),
                MediaType::new("application/protobuf"),
                DomainEvt::REVISION,
                &payload,
            )),
            Err(SagaPersistedDecodeError::Domain(
                LoadError::ContentTypeMismatch { .. }
            ))
        ));
        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&row(
                path,
                JsonCodec::CONTENT_TYPE,
                DomainEvt::REVISION + 1,
                &payload,
            )),
            Err(SagaPersistedDecodeError::Domain(
                LoadError::UnsupportedRevision { .. }
            ))
        ));
    }

    /// A row's type arrives as the string its column held. The table the
    /// framework records are classified through is keyed by the paths they are
    /// written down as, so each wire string reaches its own record.
    fn wire(text: &str) -> MaterializedPath {
        text.parse()
            .expect("a fixture wire string parses as a materialized path")
    }

    #[test]
    fn each_framework_wire_path_classifies_as_its_own_record() {
        let marker = ScheduleEvent::Fired {
            token: ScheduleToken {
                saga_id: SagaId::new("saga-1"),
                name: TimerName::new("reminder"),
            },
            fired_at_unix_millis: 1_700_000_000_000,
        };
        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&record_row::<ScheduleEvent>(
                wire("nitinol.saga.schedule"),
                &marker.encode()
            )),
            Ok(SagaPersisted::Schedule(_))
        ));

        let position = ConsumedPositionEvent {
            source: AggregateId::new("order-stream"),
            source_event_type: PositionSource::of(DomainEvt::EVENT_TYPE),
            sequence: 7,
        };
        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&record_row::<ConsumedPositionEvent>(
                wire("nitinol.saga.consumed"),
                &position.encode()
            )),
            Ok(SagaPersisted::Consumed(_))
        ));

        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&record_row::<LifecycleEvent>(
                wire("nitinol.saga.lifecycle"),
                &LifecycleEvent::Ended.encode()
            )),
            Ok(SagaPersisted::Lifecycle(LifecycleEvent::Ended))
        ));
    }

    #[test]
    fn an_unknown_reserved_wire_path_is_refused_naming_the_path_it_carried() {
        let unknown = wire("nitinol.saga.from_a_later_version");

        match SagaPersisted::<DomainEvt>::classify(&domain_row(unknown.clone(), &[])) {
            Err(SagaPersistedDecodeError::UnknownReservedRecord(reported)) => {
                assert_eq!(reported, unknown)
            }
            _ => panic!("a reserved path no framework record owns must be refused"),
        }
    }

    /// A path beneath a framework record is not that record: the table is
    /// looked up by the whole path, and the path is still inside the reserved
    /// namespace.
    #[test]
    fn a_path_beneath_a_framework_record_is_refused_rather_than_read_as_that_record() {
        let marker = ScheduleEvent::Fired {
            token: ScheduleToken {
                saga_id: SagaId::new("saga-1"),
                name: TimerName::new("reminder"),
            },
            fired_at_unix_millis: 1_700_000_000_000,
        };

        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&record_row::<ScheduleEvent>(
                wire("nitinol.saga.schedule.Late"),
                &marker.encode()
            )),
            Err(SagaPersistedDecodeError::UnknownReservedRecord(_))
        ));
    }

    #[test]
    fn the_reserved_root_itself_is_refused() {
        assert!(matches!(
            SagaPersisted::<DomainEvt>::classify(&domain_row(wire("nitinol"), &[])),
            Err(SagaPersistedDecodeError::UnknownReservedRecord(_))
        ));
    }

    /// The reserved namespace is judged on segment boundaries, so a path that
    /// only shares the root's spelling as a string prefix is the domain's.
    #[test]
    fn a_path_sharing_only_the_spelling_of_the_reserved_root_is_a_domain_event() {
        let event = DomainEvt {
            note: "outside".to_owned(),
        };
        let payload = <JsonCodec as Codec<DomainEvt>>::encode(&event).expect("encode");

        match SagaPersisted::<DomainEvt>::classify(&domain_row(
            wire("nitinolx.saga.schedule"),
            &payload,
        )) {
            Ok(SagaPersisted::Domain(decoded)) => assert_eq!(decoded, event),
            _ => panic!("a path outside the reserved namespace must classify as Domain"),
        }
    }

    #[test]
    fn a_domain_wire_path_classifies_as_domain() {
        let event = DomainEvt {
            note: "from the wire".to_owned(),
        };
        let payload = <JsonCodec as Codec<DomainEvt>>::encode(&event).expect("encode");

        match SagaPersisted::<DomainEvt>::classify(&domain_row(
            wire("persisted_unit_test.Domain"),
            &payload,
        )) {
            Ok(SagaPersisted::Domain(decoded)) => assert_eq!(decoded, event),
            _ => panic!("a path outside the reserved namespace must classify as Domain"),
        }
    }
}
