//! The access level a conversation's latest turn ran with, wherever it was
//! sent from (this composer, the phone, a room). The composer's chip follows
//! it, so a level picked on the phone shows here and the next message keeps
//! it instead of falling back to this desktop's own older pick.

use dcc_core::domain::provider::ProviderApprovalPolicy;
use dcc_core::domain::session::{SessionEventKind, SessionEventRecord};

/// The latest turn that recorded a level, with its id. Turns persisted
/// before the level was recorded are skipped.
pub fn latest_turn_access(
    events: &[SessionEventRecord],
) -> Option<(String, ProviderApprovalPolicy)> {
    events.iter().rev().find_map(|event| match &event.kind {
        SessionEventKind::TurnStarted {
            turn_id,
            approval_policy: Some(policy),
            ..
        } => Some((turn_id.0.clone(), *policy)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::session::{SessionId, TurnId};

    fn turn(sequence: u64, id: &str, policy: Option<ProviderApprovalPolicy>) -> SessionEventRecord {
        SessionEventRecord {
            event_id: format!("e{sequence}"),
            session_id: SessionId("s".into()),
            sequence,
            occurred_at: String::new(),
            kind: SessionEventKind::TurnStarted {
                turn_id: TurnId(id.into()),
                prompt: "oi".into(),
                plan_mode: None,
                model: None,
                evidence: None,
                retry_of_turn_id: None,
                approval_policy: policy,
            },
        }
    }

    #[test]
    fn the_latest_recorded_level_wins() {
        let events = vec![
            turn(1, "t1", Some(ProviderApprovalPolicy::Auto)),
            turn(2, "t2", Some(ProviderApprovalPolicy::FullAccess)),
            turn(3, "t3", None),
        ];
        assert_eq!(
            latest_turn_access(&events),
            Some(("t2".into(), ProviderApprovalPolicy::FullAccess))
        );
        assert_eq!(latest_turn_access(&[]), None);
    }
}
