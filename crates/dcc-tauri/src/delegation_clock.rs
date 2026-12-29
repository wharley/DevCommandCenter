//! A delegation's time budget pays for work, not for waiting: while the
//! child has a question or an approval nobody answered, its clock stops.
//! Without this a child that asked something and got its answer half an
//! hour later was killed for being slow.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use dcc_core::domain::session::{SessionEventKind, SessionEventRecord};

/// Seconds between `since` and `now` in which the child was held by an
/// unanswered question or approval.
pub(crate) fn seconds_waiting(
    events: &[SessionEventRecord],
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> i64 {
    let mut pending: HashSet<&str> = HashSet::new();
    let mut held_from: Option<DateTime<Utc>> = None;
    let mut total = 0;
    for event in events {
        match &event.kind {
            SessionEventKind::TurnUserInputRequested { request_id, .. }
            | SessionEventKind::TurnPermissionRequested { request_id, .. } => {
                pending.insert(request_id);
            }
            SessionEventKind::TurnUserInputResolved { request_id, .. }
            | SessionEventKind::TurnPermissionResolved { request_id, .. } => {
                pending.remove(request_id.as_str());
            }
            SessionEventKind::TurnStarted { .. }
            | SessionEventKind::TurnCompleted { .. }
            | SessionEventKind::TurnAborted { .. } => pending.clear(),
            _ => continue,
        }
        let Ok(at) = DateTime::parse_from_rfc3339(&event.occurred_at) else {
            continue;
        };
        let at = at.with_timezone(&Utc).max(since);
        match (pending.is_empty(), held_from) {
            (false, None) => held_from = Some(at),
            (true, Some(from)) => {
                total += (at - from).num_seconds().max(0);
                held_from = None;
            }
            _ => {}
        }
    }
    if let Some(from) = held_from {
        total += (now - from).num_seconds().max(0);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::session::{SessionId, TurnId};

    fn at(minute: u32) -> DateTime<Utc> {
        format!("2026-12-29T10:{minute:02}:00Z")
            .parse()
            .expect("time")
    }

    fn event(minute: u32, kind: SessionEventKind) -> SessionEventRecord {
        SessionEventRecord {
            event_id: format!("e-{minute}"),
            session_id: SessionId("child".into()),
            sequence: u64::from(minute),
            occurred_at: at(minute).to_rfc3339(),
            kind,
        }
    }

    fn asked(minute: u32, id: &str) -> SessionEventRecord {
        event(
            minute,
            SessionEventKind::TurnUserInputRequested {
                turn_id: TurnId("t".into()),
                request_id: id.into(),
                questions: Vec::new(),
            },
        )
    }

    fn answered(minute: u32, id: &str) -> SessionEventRecord {
        event(
            minute,
            SessionEventKind::TurnUserInputResolved {
                turn_id: TurnId("t".into()),
                request_id: id.into(),
                answers: Vec::new(),
            },
        )
    }

    #[test]
    fn only_the_time_held_by_a_question_counts() {
        let events = [
            asked(5, "a"),
            asked(6, "b"),
            answered(10, "a"),
            answered(20, "b"),
        ];
        assert_eq!(seconds_waiting(&events, at(0), at(30)), 15 * 60);
        // Still waiting: up to now. Before the clock started: not at all.
        assert_eq!(seconds_waiting(&events[..1], at(0), at(30)), 25 * 60);
        assert_eq!(seconds_waiting(&events, at(12), at(30)), 8 * 60);
        assert_eq!(seconds_waiting(&events, at(25), at(30)), 0);
    }
}
