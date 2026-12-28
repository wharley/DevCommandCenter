//! `dcc_watch`: a resident agent asks DCC, in its own conversation, to keep
//! an eye on something (`dcc_core::domain::agent_watch`) — a pull request's
//! checks, a branch's head, a public page — or to look again later. DCC
//! checks it itself and wakes the conversation only when it changed. The
//! first check runs now: what fails to read is refused at once, and what
//! reads becomes the starting point.

use chrono::{Duration, Utc};
use dcc_core::domain::agent_access::AccessLevel;
use dcc_core::domain::agent_watch::{
    describe, target_error, AgentWatch, Observation, WatchState, WatchTarget,
    DEFAULT_EVERY_MINUTES, MAX_CHECK_BACK_MINUTES, MAX_EVERY_MINUTES, MAX_NOTE_CHARS,
    MAX_URL_CHARS, MIN_EVERY_MINUTES,
};
use dcc_core::domain::session::SessionId;
use dcc_infra::db::WatchSaved;
use dcc_tauri::state::SessionCommandState;
use serde::Deserialize;
use serde_json::{json, Value};

pub const WATCH_TOOL: &str = "dcc_watch";

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WatchArgs {
    action: String,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    repository: Option<String>,
    #[serde(default)]
    number: Option<u64>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    remote: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    in_minutes: Option<u32>,
    #[serde(default)]
    every_minutes: Option<u32>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    watch_id: Option<String>,
}

enum Request {
    Add {
        target: WatchTarget,
        every: u32,
        note: String,
    },
    List,
    Remove(String),
}

fn trimmed(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

impl WatchArgs {
    fn request(self) -> Result<Request, String> {
        match self.action.as_str() {
            "list" => return Ok(Request::List),
            "remove" => {
                return trimmed(&self.watch_id)
                    .map(Request::Remove)
                    .ok_or_else(|| "Pass watchId, from action list.".to_string())
            }
            "add" => {}
            other => return Err(format!("Unknown action {other:?}: add, list or remove.")),
        }
        let need = |value: Option<String>, name: &str| {
            value.ok_or_else(|| format!("type {} needs {name}.", self.kind.as_deref().unwrap_or("")))
        };
        let target = match self.kind.as_deref() {
            Some("pr-checks") => WatchTarget::PrChecks {
                repository: need(trimmed(&self.repository), "repository (owner/name)")?,
                number: self.number.ok_or("type pr-checks needs number.")?,
            },
            Some("branch-head") => WatchTarget::BranchHead {
                project_id: need(trimmed(&self.project_id), "projectId")?,
                branch: need(trimmed(&self.branch), "branch")?,
                remote: trimmed(&self.remote),
            },
            Some("url") => WatchTarget::Url {
                url: need(trimmed(&self.url), "url")?,
            },
            Some("check-back") => {
                let minutes = self.in_minutes.ok_or("type check-back needs inMinutes.")?;
                WatchTarget::CheckBack {
                    at: (Utc::now() + Duration::minutes(minutes.max(1) as i64)).to_rfc3339(),
                }
            }
            _ => return Err("Pass type: pr-checks, branch-head, url or check-back.".to_string()),
        };
        if let Some(error) = target_error(&target, Utc::now()) {
            return Err(error);
        }
        let note: String = trimmed(&self.note).unwrap_or_default();
        if note.chars().count() > MAX_NOTE_CHARS {
            return Err(format!("note is at most {MAX_NOTE_CHARS} characters."));
        }
        let every = self
            .every_minutes
            .unwrap_or(DEFAULT_EVERY_MINUTES)
            .clamp(MIN_EVERY_MINUTES, MAX_EVERY_MINUTES);
        Ok(Request::Add { target, every, note })
    }
}

/// The first check may run `gh` or reach a page.
const RPC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

pub fn rpc_timeout(request: &Value) -> Option<std::time::Duration> {
    (request.get("method").and_then(Value::as_str) == Some("tools/call")
        && request.pointer("/params/name").and_then(Value::as_str) == Some(WATCH_TOOL))
    .then_some(RPC_TIMEOUT)
}

pub fn is_watch_tool(name: &str) -> bool {
    name == WATCH_TOOL
}

pub fn definition() -> Value {
    json!({
        "name": WATCH_TOOL,
        "description": "Only in your own conversation as a DCC resident agent: when the person asks you to keep an eye on something, or you say you will look again later, ask DCC to watch it instead of polling or promising. DCC checks it itself and wakes this conversation only when it changed, telling you before → after (the first check is the starting point; at most 4 wakes a day per watch; a failed check never wakes). pr-checks: a pull request's state, its checks and whether it merges, in a repository of your projects; it ends by itself once the PR is merged or closed. branch-head: a branch's head commit in one of your projects, local or on a remote. url: a public https page's status and content. check-back: one wake after inMinutes, to look again. The same request again returns the watch already there. list shows yours; remove ends one when it is no longer needed. Tell the person in one line what you are watching.",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "action": {"type": "string", "enum": ["add", "list", "remove"]},
                "type": {"type": "string", "enum": ["pr-checks", "branch-head", "url", "check-back"], "description": "For add."},
                "repository": {"type": "string", "maxLength": 200, "description": "pr-checks: owner/name, or the project's name."},
                "number": {"type": "integer", "minimum": 1, "description": "pr-checks: the pull request's number."},
                "projectId": {"type": "string", "maxLength": 200, "description": "branch-head: the project's name, as dcc_overview lists it."},
                "branch": {"type": "string", "maxLength": 250, "description": "branch-head: the branch name."},
                "remote": {"type": "string", "maxLength": 100, "description": "branch-head: a remote such as origin; omit for the local branch."},
                "url": {"type": "string", "maxLength": MAX_URL_CHARS, "description": "url: a public https address."},
                "inMinutes": {"type": "integer", "minimum": 1, "maximum": MAX_CHECK_BACK_MINUTES, "description": "check-back: when to look again."},
                "everyMinutes": {"type": "integer", "minimum": MIN_EVERY_MINUTES, "maximum": MAX_EVERY_MINUTES, "description": "How often DCC checks; default 5."},
                "note": {"type": "string", "maxLength": MAX_NOTE_CHARS, "description": "What you will do when it changes, in the person's language; you get it back on the wake."},
                "watchId": {"type": "string", "maxLength": 64, "description": "remove: the watch, from list."}
            },
            "required": ["action"]
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true}
    })
}

pub fn call_is_well_formed(arguments: &Option<Value>) -> bool {
    arguments.as_ref().is_some_and(|arguments| {
        serde_json::from_value::<WatchArgs>(arguments.clone())
            .map_err(|error| error.to_string())
            .and_then(WatchArgs::request)
            .is_ok()
    })
}

fn text(message: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": message}], "isError": is_error})
}

/// A watch, as `list` shows it.
fn shown(watch: &AgentWatch) -> Value {
    let state = &watch.state;
    // A check-back runs once, at its time: an interval would read as a
    // delay (`everyMinutes` made an agent expect up to 5 min late).
    let every = match &watch.target {
        WatchTarget::CheckBack { .. } => None,
        _ => Some(watch.every_minutes),
    };
    json!({
        "watchId": watch.id,
        "what": describe(&watch.target),
        "everyMinutes": every,
        "note": watch.note,
        "value": state.value,
        "checkedAt": state.checked_at,
        "lastChange": state.last_change,
        "wakesToday": state.wakes_on_day,
        "lastError": state.last_error,
    })
}

fn value_line(state: &WatchState) -> String {
    state
        .value
        .as_ref()
        .map(|value| {
            value
                .iter()
                .map(|(key, value)| format!("{key}: {value}"))
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default()
}

pub async fn dispatch(
    sessions: &SessionCommandState,
    session_id: &str,
    arguments: Option<Value>,
) -> Value {
    let request = match arguments
        .ok_or_else(|| "Pass action: add, list or remove.".to_string())
        .and_then(|arguments| {
            serde_json::from_value::<WatchArgs>(arguments).map_err(|error| error.to_string())
        })
        .and_then(WatchArgs::request)
    {
        Ok(request) => request,
        Err(error) => return text(error, true),
    };
    let session = SessionId(session_id.to_string());
    let agent = match sessions.watching_agent(&session) {
        Ok(agent) => agent,
        Err(error) => return text(error.to_string(), true),
    };
    match request {
        Request::List => {
            let mine: Vec<Value> = sessions
                .list_agent_watches()
                .unwrap_or_default()
                .iter()
                .filter(|watch| watch.agent_id == agent.id)
                .map(shown)
                .collect();
            text(serde_json::to_string_pretty(&json!({"watches": mine})).unwrap_or_default(), false)
        }
        Request::Remove(id) => match sessions.delete_agent_watch(&agent.id, &id) {
            Ok(true) => text("Removed; DCC no longer watches it.".to_string(), false),
            Ok(false) => text(format!("You have no watch {id}; see action list."), true),
            Err(error) => text(error.to_string(), true),
        },
        Request::Add {
            mut target,
            every,
            note,
        } => {
            if matches!(target, WatchTarget::PrChecks { .. })
                && agent.tool_access.groups.get("github") == Some(&AccessLevel::None)
            {
                return text(dcc_core::domain::agent_access::ACCESS_DENIED.to_string(), true);
            }
            // The first check now: a target that does not read is refused,
            // one that reads is the starting point.
            let first = if matches!(target, WatchTarget::CheckBack { .. }) {
                None
            } else {
                let db_path = sessions.database_file().to_path_buf();
                let projects = agent.projects.clone();
                let probe = target.clone();
                let seen = tokio::task::spawn_blocking(move || {
                    let target = crate::watch_probes::canonical(&db_path, &projects, probe)?;
                    let seen = crate::watch_probes::observe(&db_path, &projects, &target);
                    Ok::<_, String>((target, seen))
                })
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
                match seen {
                    Ok((canonical, Observation::Seen(value))) => {
                        target = canonical;
                        Some(value)
                    }
                    Ok((_, Observation::Failed(error))) | Err(error) => {
                        return text(format!("DCC could not read it, so it is not watching: {error}"), true)
                    }
                }
            };
            let saved = match sessions.add_watch_for_session(&session, target, &note, every) {
                Ok((_, saved)) => saved,
                Err(error) => return text(error.to_string(), true),
            };
            match saved {
                WatchSaved::Existing(watch) => text(
                    format!(
                        "You already watch {} (watch {}); nothing new. Now: {}.",
                        describe(&watch.target),
                        watch.id,
                        value_line(&watch.state)
                    ),
                    false,
                ),
                WatchSaved::New(mut watch) => {
                    if let Some(value) = first {
                        watch.state = WatchState {
                            value: Some(value),
                            checked_at: Some(Utc::now().to_rfc3339()),
                            ..WatchState::default()
                        };
                        let _ = sessions.save_agent_watch_state(&watch.id, &watch.state);
                    }
                    let what = match &watch.target {
                        WatchTarget::CheckBack { at } => format!("DCC wakes you once at {at}."),
                        target => format!(
                            "DCC watches {} every {} min and wakes you only when it changes. Now: {}.",
                            describe(target),
                            watch.every_minutes,
                            value_line(&watch.state)
                        ),
                    };
                    text(
                        format!("{what} (watch {}). Tell the person in one line what you are watching and stop.", watch.id),
                        false,
                    )
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watch_needs_what_its_type_reads() {
        let good = [
            json!({"action": "add", "type": "pr-checks", "repository": "acme/app", "number": 12}),
            json!({"action": "add", "type": "branch-head", "projectId": "p", "branch": "main", "remote": "origin"}),
            json!({"action": "add", "type": "url", "url": "https://status.acme.com"}),
            json!({"action": "add", "type": "check-back", "inMinutes": 20, "note": "ver o deploy"}),
            json!({"action": "list"}),
            json!({"action": "remove", "watchId": "w1"}),
        ];
        for call in good {
            assert!(call_is_well_formed(&Some(call.clone())), "{call}");
        }
        let bad = [
            json!({"action": "add", "type": "pr-checks", "repository": "acme/app"}),
            json!({"action": "add", "type": "url", "url": "http://acme.com"}),
            json!({"action": "add", "type": "branch-head", "projectId": "p", "branch": "--upload-pack=x"}),
            json!({"action": "add", "type": "shell", "command": "curl x"}),
            json!({"action": "remove"}),
            json!({"action": "watch"}),
        ];
        for call in bad {
            assert!(!call_is_well_formed(&Some(call.clone())), "{call}");
        }
        assert_eq!(definition()["name"], WATCH_TOOL);
    }

    #[test]
    fn a_check_back_lists_no_interval() {
        let watch = |target| AgentWatch {
            id: "w1".to_string(),
            agent_id: "a".to_string(),
            session_id: "s".to_string(),
            target,
            note: String::new(),
            every_minutes: 5,
            created_at: "2026-12-15T15:00:00Z".to_string(),
            state: WatchState::default(),
        };
        let back = shown(&watch(WatchTarget::CheckBack {
            at: "2026-12-15T15:05:00Z".to_string(),
        }));
        assert!(back["everyMinutes"].is_null());
        let page = shown(&watch(WatchTarget::Url {
            url: "https://example.com".to_string(),
        }));
        assert_eq!(page["everyMinutes"], 5);
    }
}
