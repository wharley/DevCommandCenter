//! The phone's "Agentes": each resident agent, with its mascot, how it is,
//! its latest news and its own conversation to open. Read from DCC's database like the
//! desktop's strip; whether a trigger is on comes from the desktop's own
//! `agent-triggers.json` beside it. Like the attention snapshot, a phone
//! that sends back the `snapshotId` it holds as `after` gets
//! `{unchanged, snapshotId}` while nothing changed.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use dcc_core::domain::agent::{ResidentAgent, ReviewerPresetText};
use dcc_core::domain::agent_conversation::home_project_id;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use dcc_core::domain::attention::SessionActivityInput;
use dcc_core::domain::timeline::{Role, TimelineMessage};
use dcc_core::domain::workspace::WorkspaceId;
use dcc_infra::db::{AgentSessionBinding, SqliteSessionRepo};

use super::*;

#[derive(Debug, Default, Deserialize)]
pub(super) struct AgentsQuery {
    /// The `snapshotId` the phone already holds.
    after: Option<String>,
}

/// A session's activity and when its last turn finished.
pub(super) struct Activity {
    pub input: SessionActivityInput,
    pub completed_at: Option<String>,
}

/// The desktop's "now" line, as facts: the task it runs (title and when the
/// turn started) or, without one, whether its own conversation is answering.
fn now_view(
    sessions: &[&AgentSessionBinding],
    activity: &HashMap<String, Activity>,
    home: &str,
) -> Value {
    let running = |binding: &&&AgentSessionBinding| {
        activity
            .get(&binding.session_id)
            .is_some_and(|activity| activity.input.is_running())
    };
    let task = sessions
        .iter()
        .filter(running)
        .filter(|binding| binding.project_id != home)
        .find(|binding| {
            binding
                .title
                .as_deref()
                .is_some_and(|title| !title.is_empty())
        });
    match task {
        Some(binding) => json!({
            "task": binding.title,
            "startedAt": activity
                .get(&binding.session_id)
                .and_then(|activity| activity.input.last_turn_started_at.clone()),
        }),
        None => json!({
            "replying": sessions
                .iter()
                .filter(running)
                .any(|binding| binding.project_id == home),
        }),
    }
}

/// The agents with a trigger on, from the desktop's file; none when it is
/// missing or unreadable.
fn watching(app_data: &Path) -> HashSet<String> {
    std::fs::read_to_string(app_data.join("agent-triggers.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|stored| stored.get("on").and_then(Value::as_object).cloned())
        .map(|on| {
            on.into_iter()
                .filter(|(_, triggers)| triggers.as_array().is_some_and(|list| !list.is_empty()))
                .map(|(agent, _)| agent)
                .collect()
        })
        .unwrap_or_default()
}

/// How much of the coordinator's last answer the home shows.
const SAID_CHARS: usize = 240;

/// The coordinator's last settled answer, its first paragraph cut short:
/// the home's "Equipe" heads the team with it.
fn last_said(messages: &[TimelineMessage]) -> Option<Value> {
    let message = messages.iter().rev().find(|message| {
        message.role == Role::Assistant
            && message.turn_settled
            && !message.content.trim().is_empty()
    })?;
    let first = message
        .content
        .trim()
        .split("\n\n")
        .next()
        .unwrap_or_default();
    let text: String = first.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = text.chars().take(SAID_CHARS).collect();
    Some(json!({
        "text": if cut.len() < text.len() { format!("{}…", cut.trim_end()) } else { cut },
        "at": message.turn_ended_at.clone().or_else(|| message.created_at.clone()),
    }))
}

/// What the phone shows, newest-news aside: `needsYou`, `working`,
/// `watching` or `asleep`.
pub(super) fn agents_view(
    agents: &[ResidentAgent],
    bindings: &[AgentSessionBinding],
    activity: &HashMap<String, Activity>,
    watching: &HashSet<String>,
) -> Value {
    let list: Vec<Value> = agents
        .iter()
        .map(|agent| {
            let sessions: Vec<&AgentSessionBinding> = bindings
                .iter()
                .filter(|binding| binding.agent_id == agent.id)
                .collect();
            let running = |waiting: bool| {
                sessions.iter().any(|binding| {
                    activity.get(&binding.session_id).is_some_and(|activity| {
                        activity.input.is_running()
                            && activity.input.waiting_reason().is_some() == waiting
                    })
                })
            };
            let state = if running(true) {
                "needsYou"
            } else if running(false) {
                "working"
            } else if watching.contains(&agent.id) {
                "watching"
            } else {
                "asleep"
            };
            let home = home_project_id(&agent.id);
            let home_session = sessions
                .iter()
                .filter(|binding| binding.project_id == home)
                .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
                .map(|binding| binding.session_id.clone());
            let last = sessions
                .iter()
                .filter_map(|binding| {
                    let at = activity.get(&binding.session_id)?.completed_at.clone()?;
                    Some((at, *binding))
                })
                .max_by(|left, right| left.0.cmp(&right.0))
                .map(|(at, binding)| {
                    json!({
                        "sessionId": binding.session_id,
                        "title": binding.title,
                        "at": at,
                        "inConversation": binding.project_id == home,
                    })
                });
            json!({
                "id": agent.id,
                "name": agent.name,
                "preset": agent.preset,
                "avatar": {
                    "color": agent.avatar.color,
                    "arms": agent.avatar.arms,
                    "eyes": agent.avatar.eyes,
                    "shape": agent.avatar.shape,
                    "accessory": agent.avatar.accessory,
                },
                "state": state,
                "now": now_view(&sessions, activity, &home),
                "conversationSessionId": home_session,
                "last": last,
            })
        })
        .collect();
    json!({ "agents": list })
}

/// The view from DCC's database and the desktop's trigger file.
fn read(db_path: &Path, app_data: &Path) -> Result<Value, String> {
    let repo = SqliteSessionRepo::open_read_only(db_path).map_err(|error| error.to_string())?;
    let agents = repo
        .list_stored_resident_agents(&ReviewerPresetText::default())
        .map_err(|error| error.to_string())?;
    let bindings = repo
        .list_agent_session_bindings()
        .map_err(|error| error.to_string())?;
    let coordinator_said = agents
        .iter()
        .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
        .and_then(|agent| {
            let home = home_project_id(&agent.id);
            bindings
                .iter()
                .filter(|binding| binding.agent_id == agent.id && binding.project_id == home)
                .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
                .map(|binding| (agent.id.clone(), binding.session_id.clone()))
        })
        .and_then(|(agent, session)| {
            let messages = super::room_feed::messages(&repo, &session).ok()?;
            Some((agent, last_said(&messages)?))
        });
    let mut workspaces: Vec<&str> = bindings
        .iter()
        .map(|binding| binding.workspace_id.as_str())
        .collect();
    workspaces.sort_unstable();
    workspaces.dedup();
    let mut activity = HashMap::new();
    for workspace in workspaces {
        let summaries = repo
            .list_workspace_sessions(&WorkspaceId(workspace.to_string()))
            .map_err(|error| error.to_string())?;
        for summary in summaries {
            activity.insert(
                summary.session.id.0.clone(),
                Activity {
                    input: SessionActivityInput::from_summary(&summary),
                    completed_at: summary.last_turn_completed_at.clone(),
                },
            );
        }
    }
    let mut view = agents_view(&agents, &bindings, &activity, &watching(app_data));
    if let Some((agent, said)) = coordinator_said {
        if let Some(entry) = view["agents"]
            .as_array_mut()
            .and_then(|list| list.iter_mut().find(|entry| entry["id"] == agent.as_str()))
        {
            entry["said"] = said;
        }
    }
    Ok(view)
}

pub(super) async fn agents(
    State(backend): State<Arc<HttpBackend>>,
    Query(query): Query<AgentsQuery>,
) -> Result<Json<Value>, HttpApiError> {
    let db_path = backend.workspace.db_path.clone();
    let app_data = db_path.parent().map(Path::to_path_buf).unwrap_or_default();
    let value = tokio::task::spawn_blocking(move || read(&db_path, &app_data))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::internal)?;
    Ok(Json(attention::conditional_snapshot(
        value,
        query.after.as_deref(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::agent::AgentAvatar;

    fn agent(id: &str, preset: &str) -> ResidentAgent {
        ResidentAgent {
            id: id.into(),
            name: id.into(),
            role: String::new(),
            kickoff_prompt: String::new(),
            offer_prompt: String::new(),
            extra_instructions: String::new(),
            provider_id: None,
            model: None,
            effort: None,
            avatar: AgentAvatar {
                shape: "octopus".to_string(),
                accessory: "none".to_string(),
                color: "violet".into(),
                arms: 3,
                eyes: "round".into(),
            },
            projects: Vec::new(),
            monthly_token_limit: None,
            tool_access: Default::default(),
            auto_start_tasks: false,
            may_call: Vec::new(),
            account_id: None,
            paths: Vec::new(),
            skills: Vec::new(),
            limit_override_month: None,
            preset: Some(preset.into()),
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn binding(session: &str, agent: &str, project: &str, at: &str) -> AgentSessionBinding {
        AgentSessionBinding {
            session_id: session.into(),
            agent_id: agent.into(),
            workspace_id: format!("w-{session}"),
            project_id: project.into(),
            title: Some(format!("Tarefa {session}")),
            updated_at: at.into(),
        }
    }

    fn activity(running: bool, waiting: bool, completed: Option<&str>) -> Activity {
        Activity {
            input: SessionActivityInput {
                session_updated_at: String::new(),
                projection_state: if running { "active" } else { "completed" }.into(),
                active_turn_id: running.then(|| "t".to_string()),
                projection_updated_at: None,
                turn_count: 1,
                last_turn_state: Some(if running { "running" } else { "completed" }.into()),
                last_turn_started_at: None,
                last_turn_completed_at: completed.map(str::to_string),
                last_turn_awaiting_user: waiting.then(|| "permission".to_string()),
                last_turn_awaiting_since: None,
                usage_limit: None,
            },
            completed_at: completed.map(str::to_string),
        }
    }

    #[test]
    fn each_agent_with_its_state_conversation_and_news() {
        let agents = [agent("rev", "reviewer"), agent("res", "")];
        let bindings = [
            binding("s-task", "rev", "p-loja", "2026-11-07T10:00:00Z"),
            binding("s-home-old", "rev", "dcc-agent-rev", "2026-11-06T10:00:00Z"),
            binding("s-home", "rev", "dcc-agent-rev", "2026-11-07T09:00:00Z"),
            binding("s-idea", "res", "p-loja", "2026-11-07T08:00:00Z"),
        ];
        let activity = HashMap::from([
            (
                "s-task".to_string(),
                activity(false, false, Some("2026-11-07T10:05:00Z")),
            ),
            (
                "s-home".to_string(),
                activity(false, false, Some("2026-11-07T09:30:00Z")),
            ),
            ("s-idea".to_string(), activity(true, true, None)),
        ]);
        let watching = HashSet::from(["rev".to_string()]);
        let view = agents_view(&agents, &bindings, &activity, &watching);
        let list = view["agents"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["state"], "watching");
        assert_eq!(list[0]["conversationSessionId"], "s-home");
        assert_eq!(list[0]["last"]["sessionId"], "s-task");
        assert_eq!(list[0]["last"]["inConversation"], false);
        assert_eq!(list[0]["avatar"]["arms"], 3);
        assert_eq!(list[1]["state"], "needsYou");
        assert_eq!(list[1]["conversationSessionId"], Value::Null);
        assert_eq!(list[1]["last"], Value::Null);
        assert_eq!(list[0]["now"]["replying"], false);
        assert_eq!(list[1]["now"]["task"], "Tarefa s-idea");

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("agent-triggers.json"),
            r#"{"on":{"rev":["prUpdated"],"off":[]},"runs":[]}"#,
        )
        .unwrap();
        assert_eq!(watching_for(dir.path()), HashSet::from(["rev".to_string()]));
        assert!(watching_for(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn the_coordinator_heads_the_home_with_its_last_answer() {
        let answer = |content: &str, settled: bool| TimelineMessage {
            id: String::new(),
            role: Role::Assistant,
            turn_id: None,
            turn_settled: settled,
            turn_started_at: None,
            turn_ended_at: Some("2026-12-11T14:12:00Z".into()),
            assistant_phase: None,
            content: content.into(),
            label: String::new(),
            model: None,
            streaming: false,
            created_at: None,
            status: None,
            annotations: Vec::new(),
            plan_mode: false,
            answers_plan_mode: false,
            evidence: None,
            retry_of_turn_id: None,
            action: None,
            delegation: None,
            delegation_turn_id: None,
            test_run: None,
            hand_back: None,
        };
        let said = last_said(&[
            answer(
                "Frontend está no botão;\n QA quer saber.\n\nDetalhes…",
                true,
            ),
            answer("ainda escrevendo", false),
        ])
        .unwrap();
        assert_eq!(said["text"], "Frontend está no botão; QA quer saber.");
        assert_eq!(said["at"], "2026-12-11T14:12:00Z");
        let long = last_said(&[answer(&"palavra ".repeat(80), true)]).unwrap();
        assert!(long["text"].as_str().unwrap().ends_with('…'));
        assert!(last_said(&[answer("x", false)]).is_none());
    }

    fn watching_for(path: &Path) -> HashSet<String> {
        watching(path)
    }
}
