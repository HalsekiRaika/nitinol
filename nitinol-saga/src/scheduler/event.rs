//! `ScheduleEvent` — the `SystemEvent` persisted for each timer transition.
//!
//! Shaped like every framework declaration on a saga's own stream — its
//! siblings are [`crate::consumed`] and [`crate::lifecycle`]: one reserved
//! [`EventType`] (`nitinol.saga.schedule`) every timer marker is written down
//! as, with a prost `oneof` codec that owns its own serialization and carries
//! which transition — `scheduled` / `cancelled` / `fired` — the marker records.

use std::borrow::Borrow;
use std::time::Duration;

use bytes::Bytes;
use nitinol_eventsource::{SystemEvent, SystemEventDecodeError};
use nitinol_persistence::store::Journal;
use nitinol_persistence::{reserved_event, EventType, MediaType};

use crate::consumed::{
    append_consumed_position, finalize_consumed_position, ConsumedPositionEvent, ConsumedPositions,
};
use crate::id::SagaId;
use crate::observability::report_system_event;
use crate::scheduler::token::{ScheduleToken, TimerName};

mod proto {
    include!(concat!(env!("OUT_DIR"), "/nitinol.saga.schedule.rs"));
}

use self::proto::schedule_marker::Kind;
use self::proto::{Cancelled, Fired, ScheduleMarker, Scheduled};

reserved_event! {
    /// The one identity every schedule marker is written down as.
    ///
    /// What a binary linking this crate collects for the scheduler, so that
    /// the registry lists it among the binary's declarations.
    pub(crate) const SCHEDULE_MARKER {
        family = "nitinol.saga",
        type_name = "schedule",
        declared_by = ScheduleEvent,
        content_type = "application/protobuf",
    }

    // The transitions a schedule marker records — the scheduler's whole arm
    // set. A stored row names the declaration, so the transition lives in the
    // payload's `oneof`; these are the names that `oneof` is reported under.
    arm_type = ScheduleEvent;
    ScheduleEvent::Scheduled { .. } => pub(crate) SCHEDULED_ARM = "scheduled",
    ScheduleEvent::Cancelled { .. } => CANCELLED_ARM = "cancelled",
    ScheduleEvent::Fired { .. } => FIRED_ARM = "fired",
}

#[derive(Debug, thiserror::Error)]
#[error("schedule marker payload carried no `oneof` kind")]
struct MissingScheduleKind;

/// A framework-managed schedule transition persisted on the saga's own stream.
pub(crate) enum ScheduleEvent {
    Scheduled {
        token: ScheduleToken,
        after: Duration,
        /// The identity `payload` was written under —
        /// `DeadlineMessage::TYPE_NAME` / `DeadlineMessage::CODEC_NAME` at the
        /// time `Deadline::set` ran — carried beside the bytes so a later
        /// firing can be checked against what this fact says rather than only
        /// against whichever alphabet happens to be linked into the reader.
        message_type: String,
        message_codec: String,
        payload: Bytes,
        scheduled_at_unix_millis: i64,
    },
    Cancelled {
        token: ScheduleToken,
        cancelled_at_unix_millis: i64,
    },
    Fired {
        token: ScheduleToken,
        fired_at_unix_millis: i64,
    },
}

impl ScheduleEvent {
    /// The timer this marker is about.
    fn timer(&self) -> &TimerName {
        match self {
            ScheduleEvent::Scheduled { token, .. }
            | ScheduleEvent::Cancelled { token, .. }
            | ScheduleEvent::Fired { token, .. } => &token.name,
        }
    }
}

impl SystemEvent for ScheduleEvent {
    const EVENT_TYPE: &'static EventType = SCHEDULE_MARKER;
    const CONTENT_TYPE: MediaType = self::CONTENT_TYPE;
    const REVISION: u32 = self::REVISION;

    fn encode(&self) -> Bytes {
        let kind = match self {
            ScheduleEvent::Scheduled {
                token,
                after,
                message_type,
                message_codec,
                payload,
                scheduled_at_unix_millis,
            } => Kind::Scheduled(Scheduled {
                saga_id: token.saga_id.as_str().to_owned(),
                name: token.name.as_str().to_owned(),
                // Lossless nanosecond representation; saturates to u64::MAX for
                // durations longer than ~584 years (not a realistic timer).
                after_nanos: u64::try_from(after.as_nanos()).unwrap_or(u64::MAX),
                payload: payload.to_vec(),
                scheduled_at_unix_millis: *scheduled_at_unix_millis,
                message_type: message_type.clone(),
                message_codec: message_codec.clone(),
            }),
            ScheduleEvent::Cancelled {
                token,
                cancelled_at_unix_millis,
            } => Kind::Cancelled(Cancelled {
                saga_id: token.saga_id.as_str().to_owned(),
                name: token.name.as_str().to_owned(),
                cancelled_at_unix_millis: *cancelled_at_unix_millis,
            }),
            ScheduleEvent::Fired {
                token,
                fired_at_unix_millis,
            } => Kind::Fired(Fired {
                saga_id: token.saga_id.as_str().to_owned(),
                name: token.name.as_str().to_owned(),
                fired_at_unix_millis: *fired_at_unix_millis,
            }),
        };
        let marker = ScheduleMarker { kind: Some(kind) };
        Bytes::from(prost::Message::encode_to_vec(&marker))
    }

    fn decode(payload: &[u8]) -> Result<Self, SystemEventDecodeError> {
        let marker = <ScheduleMarker as prost::Message>::decode(payload)
            .map_err(SystemEventDecodeError::new)?;
        match marker.kind {
            Some(Kind::Scheduled(m)) => Ok(ScheduleEvent::Scheduled {
                token: ScheduleToken::new(SagaId::new(m.saga_id), TimerName::new(m.name)),
                after: Duration::from_nanos(m.after_nanos),
                message_type: m.message_type,
                message_codec: m.message_codec,
                payload: Bytes::from(m.payload),
                scheduled_at_unix_millis: m.scheduled_at_unix_millis,
            }),
            Some(Kind::Cancelled(m)) => Ok(ScheduleEvent::Cancelled {
                token: ScheduleToken::new(SagaId::new(m.saga_id), TimerName::new(m.name)),
                cancelled_at_unix_millis: m.cancelled_at_unix_millis,
            }),
            Some(Kind::Fired(m)) => Ok(ScheduleEvent::Fired {
                token: ScheduleToken::new(SagaId::new(m.saga_id), TimerName::new(m.name)),
                fired_at_unix_millis: m.fired_at_unix_millis,
            }),
            None => Err(SystemEventDecodeError::new(MissingScheduleKind)),
        }
    }
}

// A stored identity is matched against this record the same way it is matched
// against a domain event.  Written out by hand because the blanket that covers
// every `Event` cannot reach a `SystemEvent`: the two traits are independent
// and nothing implements both, which is also why this does not conflict with
// it.  The trait is named by path rather than imported so `EVENT_TYPE` in this
// module keeps resolving to the one `SystemEvent` states.
impl nitinol_eventsource::DeclaresEventType for ScheduleEvent {
    const EVENT_TYPE: &'static EventType = <Self as SystemEvent>::EVENT_TYPE;
}

/// Append a single schedule marker at `*sequence + 1` — plus the consumed
/// position, when `input_position` names one this append is closing out —
/// advancing `*sequence` past every row only on success: a failed store append
/// leaves the caller's sequence untouched so the next attempt does not skip
/// numbers.  Every other append site on a saga's own stream keeps the same
/// discipline — see [`crate::lifecycle::append_ended`] and
/// [`crate::consumed::settle_with_position`].
///
/// `input_position` is `None` at call sites with no upstream input to
/// consume (a timer firing), and also whenever this marker is not the append
/// closing out its input — the interpreter's `Sequence` handling only ever
/// hands the position to that one.
pub(crate) async fn append_schedule_marker(
    store: &Journal,
    saga_id: &SagaId,
    sequence: &mut u64,
    event: ScheduleEvent,
    occurred_at: jiff::Timestamp,
    input_position: Option<&ConsumedPositionEvent>,
    consumed: &mut ConsumedPositions,
) -> bool {
    let candidate = *sequence + 1;
    let mut appending = vec![event.appending(candidate, occurred_at)];
    let mut next_seq = candidate;
    let recorded_position = append_consumed_position(
        &mut appending,
        input_position,
        consumed,
        &mut next_seq,
        occurred_at,
    );

    if let Err(e) = store.append(saga_id.borrow(), appending).await {
        tracing::warn!(error = %e, "saga schedule marker append failed");
        return false;
    }
    *sequence = next_seq;
    report_system_event!(
        ScheduleEvent::EVENT_TYPE,
        event.arm(),
        saga_id.as_str(),
        timer = event.timer().as_str(),
    );
    finalize_consumed_position(consumed, saga_id.as_str(), recorded_position);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token() -> ScheduleToken {
        ScheduleToken {
            saga_id: SagaId::new("order-1"),
            name: TimerName::new("reminder"),
        }
    }

    #[test]
    fn schedule_event_reserves_a_single_event_type() {
        assert_eq!(ScheduleEvent::EVENT_TYPE, SCHEDULE_MARKER);
        assert_eq!(SCHEDULE_MARKER.to_string(), "nitinol.saga.schedule");
    }

    /// The arm a marker reports is the name of the `oneof` its payload carries.
    /// The column no longer distinguishes them, so this is the whole of what an
    /// operator has to tell one timer marker from another.
    #[test]
    fn each_marker_reports_the_transition_its_payload_carries() {
        let cases = [
            (
                ScheduleEvent::Scheduled {
                    token: token(),
                    after: Duration::from_secs(1),
                    message_type: "reminder".to_owned(),
                    message_codec: "reminder-codec".to_owned(),
                    payload: Bytes::from_static(b"p"),
                    scheduled_at_unix_millis: 5,
                },
                "scheduled",
            ),
            (
                ScheduleEvent::Cancelled {
                    token: token(),
                    cancelled_at_unix_millis: 6,
                },
                "cancelled",
            ),
            (
                ScheduleEvent::Fired {
                    token: token(),
                    fired_at_unix_millis: 7,
                },
                "fired",
            ),
        ];
        for (event, expected) in cases {
            assert_eq!(event.arm(), expected);
        }
    }

    #[test]
    fn scheduled_round_trips_through_the_enum_codec() {
        let event = ScheduleEvent::Scheduled {
            token: token(),
            after: Duration::from_millis(1_500),
            message_type: "reminder".to_owned(),
            message_codec: "reminder-codec".to_owned(),
            payload: Bytes::from_static(b"hello"),
            scheduled_at_unix_millis: 1_700_000_000_000,
        };
        match ScheduleEvent::decode(&event.encode()) {
            Ok(ScheduleEvent::Scheduled {
                token: t,
                after,
                message_type,
                message_codec,
                payload,
                scheduled_at_unix_millis,
            }) => {
                assert_eq!(t, token());
                assert_eq!(after, Duration::from_millis(1_500));
                assert_eq!(message_type, "reminder");
                assert_eq!(message_codec, "reminder-codec");
                assert_eq!(payload, Bytes::from_static(b"hello"));
                assert_eq!(scheduled_at_unix_millis, 1_700_000_000_000);
            }
            _ => panic!("expected decoded Scheduled"),
        }
    }

    // Regression: sub-millisecond and large Duration must survive the
    // encode → decode round trip without truncation.

    #[test]
    fn sub_millisecond_duration_round_trips_losslessly() {
        // 500 µs is lost entirely when stored as millis (truncates to 0).
        // With nanosecond storage it must survive the round trip exactly.
        let sub_ms = Duration::from_micros(500);
        let event = ScheduleEvent::Scheduled {
            token: token(),
            after: sub_ms,
            message_type: "reminder".to_owned(),
            message_codec: "reminder-codec".to_owned(),
            payload: Bytes::from_static(b""),
            scheduled_at_unix_millis: 0,
        };
        match ScheduleEvent::decode(&event.encode()) {
            Ok(ScheduleEvent::Scheduled { after, .. }) => {
                assert_eq!(
                    after, sub_ms,
                    "500 µs must survive encode→decode without truncation to 0"
                );
            }
            _ => panic!("expected decoded Scheduled"),
        }
    }

    #[test]
    fn large_duration_round_trips_without_unchecked_cast_truncation() {
        // A duration of ~100 years stored as nanos fits in u64 (u64::MAX nanos ≈ 584 years).
        // With millis storage this would require u64::MAX ms ≈ 584 million years — fine,
        // but the cast `u128 as u64` is unchecked and panics in debug mode on overflow.
        // Verify that both the 100-year case and a value just at the u64 nanosecond limit
        // round-trip without overflow.
        let one_hundred_years = Duration::from_secs(100 * 365 * 24 * 3600);
        let event = ScheduleEvent::Scheduled {
            token: token(),
            after: one_hundred_years,
            message_type: "reminder".to_owned(),
            message_codec: "reminder-codec".to_owned(),
            payload: Bytes::from_static(b""),
            scheduled_at_unix_millis: 0,
        };
        match ScheduleEvent::decode(&event.encode()) {
            Ok(ScheduleEvent::Scheduled { after, .. }) => {
                assert_eq!(
                    after, one_hundred_years,
                    "100-year duration must survive encode→decode"
                );
            }
            _ => panic!("expected decoded Scheduled"),
        }
    }

    #[test]
    fn cancelled_and_fired_are_discriminated_by_oneof_arm() {
        let cancelled = ScheduleEvent::Cancelled {
            token: token(),
            cancelled_at_unix_millis: 1,
        };
        let fired = ScheduleEvent::Fired {
            token: token(),
            fired_at_unix_millis: 1,
        };
        assert!(matches!(
            ScheduleEvent::decode(&cancelled.encode()),
            Ok(ScheduleEvent::Cancelled { .. })
        ));
        assert!(matches!(
            ScheduleEvent::decode(&fired.encode()),
            Ok(ScheduleEvent::Fired { .. })
        ));
    }

    #[test]
    fn decode_reports_error_for_payload_missing_oneof_kind() {
        assert!(ScheduleEvent::decode(&[]).is_err());
    }
}
