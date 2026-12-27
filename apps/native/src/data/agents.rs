//! Resident agents and what each is doing (`use-agents.ts`,
//! `agent-activity.ts`): the state of every session bound to an agent, folded
//! into one state for its avatar.

use std::collections::HashMap;

use dcc_core::domain::agent::{AgentAvatar, ResidentAgent, ReviewerPresetText};
use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::attention::SessionActivityInput;
use dcc_core::domain::session::WorkspaceSessionSummary;
use dcc_core::domain::workspace::WorkspaceId;
use dcc_infra::db::{AgentSessionBinding, SqliteSessionRepo};
use dcc_server::task_list::{TaskAgentSession, TaskList};

pub const REVIEWER_PRESET: &str = "reviewer";

/// What the agent is doing, shown on its mascot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Idle,
    Working,
    NeedsYou,
    Done,
}

impl AgentState {
    /// `agents.state.*`
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::Idle => "agents.state.idle",
            Self::Working => "agents.state.working",
            Self::NeedsYou => "agents.state.needsYou",
            Self::Done => "agents.state.done",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentSession {
    pub session_id: String,
    /// The task it runs in.
    pub workspace_id: String,
    pub state: AgentState,
    /// When its last turn finished, if it did.
    pub completed_at: Option<String>,
    pub project_id: String,
    /// The conversation's title, when the task has no name here.
    pub title: Option<String>,
    pub updated_at: String,
}

/// An agent as stored, with its sessions' live state; whether a finished
/// result is unread is the sidebar's reading marker.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentRecord {
    pub id: String,
    pub name: String,
    pub preset: Option<String>,
    pub avatar: AgentAvatar,
    /// Its own provider, model and effort; none runs on the composer's.
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// What a call asks it first.
    pub kickoff_prompt: String,
    /// DCC's role text, shown on request.
    pub role: String,
    /// What it asks after a turn leaves changes; empty: it never offers.
    pub offer_prompt: String,
    /// The person's own instructions on top of the role.
    pub extra_instructions: String,
    /// The projects it works in; empty: every project.
    pub projects: Vec<String>,
    /// Tokens a month (`agent_budget`); none: no limit.
    pub monthly_token_limit: Option<u64>,
    /// What it may use (`agent_access`); nothing set: everything.
    pub tool_access: dcc_core::domain::agent_access::ToolAccess,
    /// Starts the tasks it opens when an event woke it.
    pub auto_start_tasks: bool,
    /// Teammates it may pass the turn to itself (`agent_chain`).
    pub may_call: Vec<String>,
    /// The account its conversations start on; none: the system login.
    pub account_id: Option<String>,
    /// Its specialty (`agent_specialty`): its folders and pinned skills.
    pub paths: Vec<String>,
    pub skills: Vec<String>,
    pub sessions: Vec<AgentSession>,
}

impl AgentRecord {
    /// Whether it works in `project_id` (its call buttons, its triggers).
    pub fn works_in(&self, project_id: &str) -> bool {
        dcc_core::domain::agent_projects::works_in(&self.projects, project_id)
    }
}

/// The agent a session runs as, for its mascot (`SessionAgentBadge`).
#[derive(Clone, Debug, PartialEq)]
pub struct SessionAgent {
    pub name: String,
    pub avatar: AgentAvatar,
    /// That session's own state.
    pub state: AgentState,
}

/// Every agent's sessions, by session id (`agentBySessionId`).
pub fn by_session(agents: &[AgentRecord]) -> HashMap<String, SessionAgent> {
    agents
        .iter()
        .flat_map(|agent| {
            agent.sessions.iter().map(move |session| {
                (
                    session.session_id.clone(),
                    SessionAgent {
                        name: agent.name.clone(),
                        avatar: agent.avatar.clone(),
                        state: session.state,
                    },
                )
            })
        })
        .collect()
}

/// `loadLatestReview`: the findings of the latest review a reviewer's
/// conversation holds; `None` before its first. A later answer without the
/// block (a question to the reviewer) does not replace the review before it.
pub fn latest_review(
    db_path: &std::path::Path,
    task: &str,
    session_id: &str,
) -> Option<Vec<dcc_core::domain::review_findings::ReviewFinding>> {
    use dcc_core::domain::session::AssistantMessagePhase;
    use dcc_core::domain::timeline::{Role, project_session};
    let events = super::conversation_source::Source::of(db_path, task)
        .events_after(session_id, 0)
        .ok()?
        .events;
    project_session(&events, session_id)
        .iter()
        .rev()
        .filter(|message| {
            message.role == Role::Assistant
                && message.assistant_phase != Some(AssistantMessagePhase::Commentary)
        })
        .find_map(|message| {
            dcc_core::domain::review_findings::parse_review_findings(&message.content)
        })
}

/// `agentSessionState`
pub fn session_state(input: Option<&SessionActivityInput>) -> AgentState {
    let Some(input) = input else {
        return AgentState::Idle;
    };
    if input.is_running() {
        return if input.waiting_reason().is_some() {
            AgentState::NeedsYou
        } else {
            AgentState::Working
        };
    }
    if input.last_turn_state.as_deref() == Some("completed") {
        AgentState::Done
    } else {
        AgentState::Idle
    }
}

/// `aggregateAgentState`: most urgent first; a finished session counts only
/// while its result is unread.
pub fn aggregate(sessions: &[(AgentState, bool)]) -> AgentState {
    if sessions
        .iter()
        .any(|(state, _)| *state == AgentState::NeedsYou)
    {
        return AgentState::NeedsYou;
    }
    if sessions
        .iter()
        .any(|(state, _)| *state == AgentState::Working)
    {
        return AgentState::Working;
    }
    if sessions
        .iter()
        .any(|(state, unread)| *state == AgentState::Done && *unread)
    {
        AgentState::Done
    } else {
        AgentState::Idle
    }
}

/// `isResultUnread`
pub fn is_result_unread(completed_at: Option<&str>, seen_at: Option<&str>) -> bool {
    match (completed_at, seen_at) {
        (Some(completed), Some(seen)) => seen < completed,
        (Some(_), None) => true,
        _ => false,
    }
}

/// The agent that speaks for the row: the one that needs the person, else a
/// result not opened yet, else one at work.
pub fn lead<T>(agents: &[T], state: impl Fn(&T) -> AgentState) -> Option<&T> {
    [AgentState::NeedsYou, AgentState::Done, AgentState::Working]
        .into_iter()
        .find_map(|wanted| agents.iter().find(|agent| state(agent) == wanted))
}

/// When a conversation last changed: the session's row is not touched when
/// a turn starts, ends or waits on the person, so the latest of those counts
/// too (the team room reads a conversation again when this moves).
pub(crate) fn changed_at(summary: &WorkspaceSessionSummary) -> String {
    latest([
        Some(summary.session.updated_at.as_str()),
        summary.last_turn_started_at.as_deref(),
        summary.last_turn_completed_at.as_deref(),
        summary.last_turn_awaiting_since.as_deref(),
    ])
}

fn latest<const N: usize>(moments: [Option<&str>; N]) -> String {
    moments
        .into_iter()
        .flatten()
        .max()
        .unwrap_or_default()
        .to_string()
}

/// What each conversation is doing, when its last turn ended and when it
/// last changed, by its id.
pub(super) type Inputs = HashMap<String, (SessionActivityInput, Option<String>, String)>;

pub(super) fn inputs_of<'a>(
    summaries: impl IntoIterator<Item = &'a WorkspaceSessionSummary>,
    inputs: &mut Inputs,
) {
    for summary in summaries {
        inputs.insert(
            summary.session.id.0.clone(),
            (
                SessionActivityInput::from_summary(summary),
                summary.last_turn_completed_at.clone(),
                changed_at(summary),
            ),
        );
    }
}

/// The agents and their sessions' state, read only: this Mac's
/// conversations and the ones they have in the tasks of `machines`. The
/// built-in agents are seeded by the desktop.
pub fn load(
    sessions: &SqliteSessionRepo,
    machines: &[TaskList],
) -> anyhow::Result<Vec<AgentRecord>> {
    let agents = sessions.list_stored_resident_agents(&ReviewerPresetText::default())?;
    let mut bindings = sessions.list_agent_session_bindings()?;
    let mut inputs = Inputs::new();
    let mut workspaces: Vec<&str> = bindings
        .iter()
        .map(|binding| binding.workspace_id.as_str())
        .collect();
    workspaces.sort_unstable();
    workspaces.dedup();
    for workspace_id in workspaces {
        let summaries = sessions.list_workspace_sessions(&WorkspaceId(workspace_id.to_string()))?;
        inputs_of(&summaries, &mut inputs);
    }
    for list in machines {
        inputs_of(list.sessions.values().flatten(), &mut inputs);
        let theirs = list.team.as_deref().unwrap_or_default();
        bindings.extend(
            list.agent_sessions
                .iter()
                .filter_map(|session| of_this_team(session, &agents, theirs)),
        );
    }
    Ok(records(agents, &bindings, &inputs))
}

/// `agents` with their conversations among `bindings`.
pub(super) fn records(
    agents: Vec<ResidentAgent>,
    bindings: &[AgentSessionBinding],
    inputs: &Inputs,
) -> Vec<AgentRecord> {
    agents
        .into_iter()
        .map(|agent| {
            let sessions = bindings
                .iter()
                .filter(|binding| binding.agent_id == agent.id)
                .map(|binding| {
                    let input = inputs.get(&binding.session_id);
                    AgentSession {
                        session_id: binding.session_id.clone(),
                        workspace_id: binding.workspace_id.clone(),
                        state: session_state(input.map(|(input, _, _)| input)),
                        completed_at: input.and_then(|(_, completed, _)| completed.clone()),
                        project_id: binding.project_id.clone(),
                        title: binding.title.clone(),
                        updated_at: input
                            .map(|(_, _, changed)| changed.as_str())
                            .filter(|changed| *changed > binding.updated_at.as_str())
                            .unwrap_or(&binding.updated_at)
                            .to_string(),
                    }
                })
                .collect();
            AgentRecord {
                id: agent.id,
                name: agent.name,
                preset: agent.preset,
                avatar: agent.avatar,
                provider_id: agent.provider_id,
                model: agent.model,
                effort: agent.effort,
                kickoff_prompt: agent.kickoff_prompt,
                role: agent.role,
                offer_prompt: agent.offer_prompt,
                extra_instructions: agent.extra_instructions,
                projects: agent.projects,
                monthly_token_limit: agent.monthly_token_limit,
                tool_access: agent.tool_access,
                auto_start_tasks: agent.auto_start_tasks,
                may_call: agent.may_call,
                account_id: agent.account_id,
                paths: agent.paths,
                skills: agent.skills,
                sessions,
            }
        })
        .collect()
}

/// A machine's agent conversation as one of this Mac's team: the same agent
/// (called from here), else the one of the same preset (from a DCC older
/// than the teams, whose own Reviewer is taken for the Reviewer). What an
/// agent that lives there (`theirs`) does is its own, never this team's.
fn of_this_team(
    session: &TaskAgentSession,
    team: &[ResidentAgent],
    theirs: &[ResidentAgent],
) -> Option<AgentSessionBinding> {
    if home_agent_id(&session.binding.project_id).is_some()
        || theirs
            .iter()
            .any(|agent| agent.id == session.binding.agent_id)
    {
        return None;
    }
    let agent = team
        .iter()
        .find(|agent| agent.id == session.binding.agent_id)
        .or_else(|| {
            let preset = session.preset.as_deref()?;
            team.iter()
                .find(|agent| agent.preset.as_deref() == Some(preset))
        })?;
    Some(AgentSessionBinding {
        agent_id: agent.id.clone(),
        ..session.binding.clone()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_turn_ending_changes_the_conversation() {
        // The row stays at the person's message; the turn ended after it.
        let row = "2026-11-10T10:56:28.899763+00:00";
        let ended = "2026-11-10T10:56:53.434238+00:00";
        assert_eq!(super::latest([Some(row), None, Some(ended), None]), ended);
        assert_eq!(super::latest([Some(row), None, None, None]), row);
    }

    use super::*;

    fn input(state: Option<&str>, awaiting: Option<&str>) -> SessionActivityInput {
        SessionActivityInput {
            session_updated_at: String::new(),
            projection_state: "completed".into(),
            active_turn_id: None,
            projection_updated_at: None,
            turn_count: 1,
            last_turn_state: state.map(str::to_string),
            last_turn_started_at: None,
            last_turn_completed_at: None,
            last_turn_awaiting_user: awaiting.map(str::to_string),
            last_turn_awaiting_since: None,
            usage_limit: None,
        }
    }

    #[test]
    fn a_machines_conversation_is_the_same_agents_or_the_same_presets() {
        let agent = |id: &str, preset: Option<&str>| -> ResidentAgent {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "role": "", "kickoffPrompt": "", "offerPrompt": "",
                "extraInstructions": "", "preset": preset,
                "avatar": { "color": "#000000", "arms": 2, "eyes": "open" },
                "createdAt": "", "updatedAt": "",
            }))
            .unwrap()
        };
        let team = [agent("mac-rev", Some("reviewer")), agent("front", None)];
        let session = |agent: &str, preset: Option<&str>, project: &str| TaskAgentSession {
            binding: AgentSessionBinding {
                session_id: "s".into(),
                agent_id: agent.into(),
                workspace_id: "w".into(),
                project_id: project.into(),
                title: None,
                updated_at: String::new(),
            },
            preset: preset.map(str::to_string),
        };
        let whose =
            |session: &TaskAgentSession| of_this_team(session, &team, &[]).map(|it| it.agent_id);
        assert_eq!(
            whose(&session("front", None, "p")).as_deref(),
            Some("front")
        );
        assert_eq!(
            whose(&session("vps-rev", Some("reviewer"), "p")).as_deref(),
            Some("mac-rev")
        );
        // An agent only the machine has, and a machine's agent's own home.
        assert_eq!(whose(&session("vps-only", None, "p")), None);
        assert_eq!(whose(&session("front", None, "dcc-agent-front")), None);
        // An agent that lives there keeps its work, its id here too or not;
        // one only called there is still this team's.
        let theirs = [agent("vps-rev", Some("reviewer")), agent("front", None)];
        let whose = |session: &TaskAgentSession| {
            of_this_team(session, &team, &theirs).map(|it| it.agent_id)
        };
        assert_eq!(whose(&session("vps-rev", Some("reviewer"), "p")), None);
        assert_eq!(whose(&session("front", None, "p")), None);
        assert_eq!(
            whose(&session("mac-rev", Some("reviewer"), "p")).as_deref(),
            Some("mac-rev")
        );
    }

    #[test]
    fn a_session_reads_like_the_desktop() {
        assert_eq!(session_state(None), AgentState::Idle);
        assert_eq!(
            session_state(Some(&input(Some("running"), None))),
            AgentState::Working
        );
        assert_eq!(
            session_state(Some(&input(Some("running"), Some("permission")))),
            AgentState::NeedsYou
        );
        assert_eq!(
            session_state(Some(&input(Some("completed"), None))),
            AgentState::Done
        );
        assert_eq!(
            session_state(Some(&input(Some("aborted"), None))),
            AgentState::Idle
        );
    }

    #[test]
    fn the_most_urgent_session_wins_and_read_results_rest() {
        use AgentState::*;
        assert_eq!(aggregate(&[(Done, true), (Working, false)]), Working);
        assert_eq!(aggregate(&[(Working, false), (NeedsYou, false)]), NeedsYou);
        assert_eq!(aggregate(&[(Done, false)]), Idle);
        assert_eq!(aggregate(&[(Done, true)]), Done);
        assert!(is_result_unread(Some("2026-10-23T10:00:00Z"), None));
        assert!(!is_result_unread(
            Some("2026-10-23T10:00:00Z"),
            Some("2026-10-23T10:00:00Z")
        ));
        assert!(!is_result_unread(None, None));
        let agents = [Idle, Working, Done];
        assert_eq!(lead(&agents, |state| *state), Some(&Done));
        assert_eq!(lead(&[Idle], |state| *state), None);
    }
}
