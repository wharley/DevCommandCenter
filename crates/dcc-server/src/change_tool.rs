//! `dcc_propose_change`: a resident agent proposes a change to what exists
//! (`dcc_core::domain::agent_change`) — the projects an agent works in —
//! instead of listing steps for
//! the person. It waits as a card with the before and the after; nothing
//! changes until the person applies it. A session that runs as no agent
//! gets an error.

use dcc_core::domain::agent_change::{Change, MAX_CHANGE_REASON_CHARS, PROPOSE_CHANGE_TOOL};
use dcc_core::domain::session::SessionId;
use dcc_tauri::state::{ProposedChange, SessionCommandState};
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_NAME_CHARS: usize = 160;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ChangeArgs {
    agent: String,
    projects: Vec<String>,
    #[serde(default)]
    reason: String,
}

impl ChangeArgs {
    fn checked(self) -> Option<ProposedChange> {
        let short = |text: &str| {
            let count = text.trim().chars().count();
            count > 0 && count <= MAX_NAME_CHARS
        };
        let fits = short(&self.agent)
            && self.projects.len() <= 20
            && self.projects.iter().all(|name| short(name))
            && self.reason.chars().count() <= MAX_CHANGE_REASON_CHARS * 2;
        fits.then_some(ProposedChange {
            agent: self.agent,
            projects: self.projects,
            reason: self.reason,
        })
    }
}

pub fn is_change_tool(name: &str) -> bool {
    name == PROPOSE_CHANGE_TOOL
}

pub fn definition() -> Value {
    json!({
        "name": PROPOSE_CHANGE_TOOL,
        "description": "Only when you run as a DCC resident agent: propose a change to the projects an agent works in (agent + projects: project names, or [\"all\"]), instead of listing steps for the person. It waits as a card with the before and the after that the person applies or discards; nothing changes before that. Read dcc_team_state first and propose only what differs from it. Several changes asked together go in the same reply, one call each. It does not reach what lets an agent act without asking (\"Enviar sem perguntar\", starting tasks by itself, who it may call, triggers): those are only the person's, on the agent's page.",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "agent": {"type": "string", "minLength": 1, "maxLength": MAX_NAME_CHARS, "description": "The agent's name, as dcc_team_state shows it."},
                "projects": {"type": "array", "maxItems": 20, "items": {"type": "string", "maxLength": MAX_NAME_CHARS}, "description": "The agent's projects by name; [\"all\"]: every project."},
                "reason": {"type": "string", "maxLength": MAX_CHANGE_REASON_CHARS, "description": "Why, in one sentence, in the person's language. It shows on the card."}
            },
            "required": ["agent", "projects"]
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false}
    })
}

pub fn call_is_well_formed(arguments: &Option<Value>) -> bool {
    arguments.as_ref().is_some_and(|arguments| {
        serde_json::from_value::<ChangeArgs>(arguments.clone())
            .ok()
            .and_then(ChangeArgs::checked)
            .is_some()
    })
}

fn text(message: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": message}], "isError": is_error})
}

pub fn dispatch(
    sessions: &SessionCommandState,
    session_id: &str,
    arguments: Option<Value>,
) -> Value {
    let Some(proposed) = arguments
        .and_then(|arguments| serde_json::from_value::<ChangeArgs>(arguments).ok())
        .and_then(ChangeArgs::checked)
    else {
        return text("Pass agent and projects.".to_string(), true);
    };
    match sessions.propose_change_for_session(&SessionId(session_id.to_string()), proposed) {
        Ok((_, kept)) => {
            let what = match &kept.change {
                Change::Projects { .. } => "the agent's projects".to_string(),
                Change::Grants { .. } => "what the agent does without asking".to_string(),
            };
            text(
                format!("Proposed to the person: a change to {what}. It waits as a card they apply or discard; nothing changed yet. Tell them it is there and stop."),
                false,
            )
        }
        Err(error) => text(error.to_string(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_names_an_agent_and_one_thing_of_it() {
        for good in [
            json!({"agent": "Dev", "projects": ["Checkout", "zapp"], "reason": "só esses"}),
            json!({"agent": "Dev", "projects": ["all"]}),
        ] {
            assert!(call_is_well_formed(&Some(good.clone())), "{good}");
        }
        for bad in [
            json!({"agent": "Suporte"}),
            // Sources left for DCC Bot.
            json!({"agent": "Suporte", "source": "menções", "everyMinutes": 5}),
            json!({"agent": "Dev", "projects": ["Checkout"], "room": "Checkout"}),
            json!({"agent": "Dev", "projects": ["Checkout"], "autoStart": true}),
            json!({"agent": " ", "projects": ["Checkout"]}),
        ] {
            assert!(!call_is_well_formed(&Some(bad.clone())), "{bad}");
        }
        assert_eq!(definition()["name"], PROPOSE_CHANGE_TOOL);
    }
}
