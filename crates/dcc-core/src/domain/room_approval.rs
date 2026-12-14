//! The approval an agent's conversation waits on, for a room to ask it in
//! place (the person answers there instead of opening the conversation):
//! the oldest permission request of the open turn that is not resolved yet.
//! Read the same way by the desktop's room and the phone's.

use crate::domain::mcp_server_name::{server_name_of_wire, DCC_OWN_SERVER_NAME};
use crate::domain::session::{SessionEventKind, SessionEventRecord, TurnId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingApproval {
    pub request_id: String,
    pub tool_name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub command: Option<String>,
    pub file: Option<String>,
}

impl PendingApproval {
    /// What the request is about, on one line: its command, else its file,
    /// else its description.
    pub fn detail(&self) -> Option<String> {
        self.command
            .clone()
            .or_else(|| self.file.clone())
            .or_else(|| self.description.clone())
            .map(|detail| detail.lines().next().unwrap_or_default().to_string())
            .filter(|detail| !detail.is_empty())
    }
}

pub fn pending_approval(events: &[SessionEventRecord]) -> Option<PendingApproval> {
    let mut open_turn: Option<&TurnId> = None;
    let mut pending: Vec<PendingApproval> = Vec::new();
    for event in events {
        match &event.kind {
            SessionEventKind::TurnStarted { turn_id, .. } => {
                open_turn = Some(turn_id);
                pending.clear();
            }
            SessionEventKind::TurnCompleted { turn_id }
            | SessionEventKind::TurnAborted { turn_id, .. }
                if open_turn == Some(turn_id) =>
            {
                open_turn = None;
                pending.clear();
            }
            SessionEventKind::TurnPermissionRequested {
                turn_id,
                request_id,
                tool_name,
                title,
                description,
                command,
                file,
            } if open_turn == Some(turn_id) => pending.push(PendingApproval {
                request_id: request_id.clone(),
                tool_name: tool_name.clone(),
                title: title.clone(),
                description: description.clone(),
                command: command.clone(),
                file: file.clone(),
            }),
            SessionEventKind::TurnPermissionResolved { request_id, .. } => {
                pending.retain(|request| request.request_id != *request_id);
            }
            SessionEventKind::SessionCompleted | SessionEventKind::SessionAborted { .. } => {
                open_turn = None;
                pending.clear();
            }
            _ => {}
        }
    }
    pending.into_iter().next()
}

/// Whether "Sempre permitir" fits the tool: a connector's, not DCC's own.
pub fn may_always_allow(tool_name: &str) -> bool {
    tool_name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .is_some_and(|(server, _)| {
            server.starts_with("dcc-") && server_name_of_wire(server) != DCC_OWN_SERVER_NAME
        })
}

/// A connector's tool by its own name (`slack_search_channels`), not the
/// long name the provider sees (`mcp__dcc-<id>__slack_search_channels`).
pub fn short_tool(tool_name: &str) -> &str {
    tool_name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .map_or(tool_name, |(_, tool)| tool)
}

/// The providers that pass a denial's reason to the model themselves; any
/// other gets the reason as its next message (`denial_reason_message`).
const READS_DENIAL_REASON: [&str; 1] = ["claude_code"];

/// Whether `provider_id` reads the reason written with a denial.
pub fn reads_denial_reason(provider_id: &str) -> bool {
    READS_DENIAL_REASON.contains(&provider_id)
}

/// The next message that carries a denial's reason to a provider that
/// cannot read it with the denial.
pub fn denial_reason_message(tool: &str, reason: &str) -> String {
    format!("[DCC] I denied `{tool}`: {reason}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::SessionId;

    fn event(sequence: u64, kind: SessionEventKind) -> SessionEventRecord {
        SessionEventRecord {
            event_id: format!("e-{sequence}"),
            session_id: SessionId("s".into()),
            sequence,
            occurred_at: format!("2026-11-10T13:3{sequence}:00Z"),
            kind,
        }
    }

    fn asked(sequence: u64, request: &str) -> SessionEventRecord {
        event(
            sequence,
            SessionEventKind::TurnPermissionRequested {
                turn_id: TurnId("t".into()),
                request_id: request.into(),
                tool_name: "slack_send_message".into(),
                title: Some("Approve MCP tool call".into()),
                description: None,
                command: None,
                file: None,
            },
        )
    }

    #[test]
    fn the_open_request_is_the_one_asked() {
        let started = serde_json::from_value::<SessionEventKind>(serde_json::json!({
            "type": "turn_started", "turnId": "t", "prompt": "avisa o Daniel",
            "planMode": false, "model": null, "evidence": null, "retryOfTurnId": null,
            "approvalPolicy": "ask"
        }))
        .unwrap();
        let mut events = vec![event(1, started), asked(2, "r-1")];
        let pending = pending_approval(&events).unwrap();
        assert_eq!(pending.tool_name, "slack_send_message");
        assert_eq!(pending.detail(), None);
        events.push(event(
            3,
            SessionEventKind::TurnPermissionResolved {
                turn_id: TurnId("t".into()),
                request_id: "r-1".into(),
                behavior: "allow".into(),
            },
        ));
        assert_eq!(pending_approval(&events), None);
    }

    #[test]
    fn a_tool_reads_by_its_own_name() {
        assert_eq!(
            short_tool("mcp__dcc-slack__slack_send_message"),
            "slack_send_message"
        );
        assert_eq!(short_tool("Bash"), "Bash");
        assert!(may_always_allow("mcp__dcc-slack__slack_search"));
        assert!(may_always_allow("mcp__dcc-slack-4f2a91c7__slack_search"));
        assert!(!may_always_allow("mcp__dcc-browser-webview__click"));
        assert!(!may_always_allow(
            "mcp__dcc-browser-webview-4f2a91c7__click"
        ));
        assert!(!may_always_allow("Bash"));
    }

    #[test]
    fn a_reason_goes_with_the_denial_or_as_the_next_message() {
        assert!(reads_denial_reason("claude_code"));
        assert!(!reads_denial_reason("codex"));
        assert_eq!(
            denial_reason_message("Bash", "não mexe no banco"),
            "[DCC] I denied `Bash`: não mexe no banco"
        );
    }
}
