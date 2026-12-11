//! The phone's list of rooms: only Geral now, the team's one conversation
//! (the project rooms left with the living team's slice 3; the phone's own
//! screen follows in slice 7). It carries its last line, who works and the
//! dot: something runs, or something waits on the person. Like the
//! attention snapshot, a phone that sends back the `snapshotId` it holds as
//! `after` gets `{unchanged, snapshotId}` without a single event read.

use std::collections::HashSet;
use std::path::Path;

use dcc_core::domain::attention::{
    derive_agent_activity, AgentActivityState, SessionActivityInput,
};
use dcc_core::domain::team_room_lines::{RoomLine, Speaker};
use dcc_core::domain::workspace::WorkspaceState;
use dcc_core::ports::{DelegationRepo, WorkspaceRepo};
use dcc_infra::db::{AgentSessionBinding, SqliteSessionRepo, SqliteWorkspaceRepo};

use super::room_feed::{conversation_lines, read_team, Team};
use super::*;

/// How long a room's last line is on the list.
const LAST_CHARS: usize = 140;

#[derive(Debug, Default, Deserialize)]
pub(super) struct RoomsQuery {
    /// The `snapshotId` the phone already holds.
    after: Option<String>,
}

/// What goes on in the team: something runs, or something waits on the
/// person (waiting beats running).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presence {
    Running,
    Waiting,
}

/// The team's conversation as the list shows it, before its last line is
/// read.
struct RoomState<'a> {
    homes: Vec<&'a AgentSessionBinding>,
    working: Vec<String>,
    presence: Option<Presence>,
}

/// What goes on: `tasks_running` when a task an agent opened runs.
fn room_state(team: &Team, tasks_running: bool) -> RoomState<'_> {
    let running: Vec<&AgentSessionBinding> = team
        .bindings
        .iter()
        .filter(|binding| team.running(binding))
        .collect();
    let presence = if running
        .iter()
        .any(|binding| team.waiting(binding).is_some())
    {
        Some(Presence::Waiting)
    } else if !running.is_empty() || tasks_running {
        Some(Presence::Running)
    } else {
        None
    };
    let homes = team.homes();
    RoomState {
        working: team.working(&homes),
        presence,
        homes,
    }
}

fn snapshot_id(team: &Team, state: &RoomState<'_>) -> String {
    let mut digest = Sha256::new();
    digest.update(state.working.join(",").as_bytes());
    digest.update(format!("{:?}", state.presence).as_bytes());
    team.digest(&state.homes, &mut digest);
    digest.finalize()[..12]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `text` on one line, at most `LAST_CHARS` characters.
fn one_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= LAST_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(LAST_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

fn last_json(line: &RoomLine, team: &Team) -> Value {
    let name = team
        .agents
        .iter()
        .find(|agent| agent.id == line.agent_id)
        .map(|agent| agent.name.as_str())
        .unwrap_or_default();
    json!({
        "agentId": line.agent_id,
        "agentName": name,
        "speaker": match line.speaker {
            Speaker::Person => "person",
            Speaker::Agent => "agent",
        },
        "text": one_line(&super::room_line_json::plain(&line.text)),
        "at": line.at,
    })
}

/// Whether a task an agent opened from its conversation runs.
fn opened_task_runs(db_path: &Path, team: &Team) -> Result<bool, String> {
    let sessions = SqliteSessionRepo::open_read_only(db_path).map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Handle::current();
    let delegations = runtime
        .block_on(sessions.list_delegations(None, None))
        .map_err(|error| error.to_string())?;
    let agents_sessions: HashSet<&str> = team
        .bindings
        .iter()
        .map(|binding| binding.session_id.as_str())
        .collect();
    let opened: HashSet<String> = delegations
        .iter()
        .filter(|delegation| agents_sessions.contains(delegation.parent_session_id.0.as_str()))
        .filter_map(|delegation| delegation.budget.new_task.as_ref()?.workspace_id.clone())
        .collect();
    if opened.is_empty() {
        return Ok(false);
    }
    let workspaces = SqliteWorkspaceRepo::open(db_path).map_err(|error| error.to_string())?;
    let workspaces = runtime
        .block_on(workspaces.list_workspaces())
        .map_err(|error| error.to_string())?;
    for workspace in workspaces {
        if !opened.contains(&workspace.id.0)
            || matches!(
                workspace.state,
                WorkspaceState::Archived | WorkspaceState::Completed
            )
        {
            continue;
        }
        let inputs: Vec<SessionActivityInput> = sessions
            .list_workspace_sessions(&workspace.id)
            .map_err(|error| error.to_string())?
            .iter()
            .map(SessionActivityInput::from_summary)
            .collect();
        if derive_agent_activity(&inputs)
            .is_some_and(|activity| activity.state == AgentActivityState::Active)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn read_rooms(db_path: &Path, after: Option<&str>) -> Result<Value, String> {
    let repo = SqliteSessionRepo::open_read_only(db_path).map_err(|error| error.to_string())?;
    let team = read_team(&repo)?;
    let state = room_state(&team, opened_task_runs(db_path, &team)?);
    let snapshot = snapshot_id(&team, &state);
    if after == Some(snapshot.as_str()) {
        return Ok(json!({ "unchanged": true, "snapshotId": snapshot }));
    }
    // The newest conversation holds the last line.
    let last = match state.homes.last() {
        // What a person would read: not a wake nor a quiet answer.
        Some(home) => super::room_line_json::shown(conversation_lines(
            &repo,
            &home.agent_id,
            &home.session_id,
        )?)
        .into_iter()
        .rev()
        .find(|line| super::room_line_json::wake(line).is_none()),
        None => None,
    };
    let at = last
        .as_ref()
        .map(|line| line.at.clone())
        .or_else(|| state.homes.last().map(|home| team.changed_at(home)));
    let geral = json!({
        "id": Value::Null,
        "name": "Geral",
        "last": last.as_ref().map(|line| last_json(line, &team)),
        "working": state.working,
        "needsYou": state.presence == Some(Presence::Waiting),
        "running": state.presence.is_some(),
        "at": at,
    });
    Ok(json!({ "snapshotId": snapshot, "rooms": [geral] }))
}

/// `GET /api/v1/mobile/rooms`
pub(super) async fn list(
    State(backend): State<Arc<HttpBackend>>,
    Query(query): Query<RoomsQuery>,
) -> Result<Json<Value>, HttpApiError> {
    let db_path = backend.workspace.db_path.clone();
    let value = tokio::task::spawn_blocking(move || read_rooms(&db_path, query.after.as_deref()))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::internal)?;
    Ok(Json(value))
}

#[cfg(test)]
mod tests {
    use super::super::room_feed::tests::team;
    use super::*;

    #[test]
    fn the_team_with_what_goes_on() {
        let team = team();
        let state = room_state(&team, false);
        // Dev waits on a permission in its conversation.
        assert_eq!(state.working, ["dev"]);
        assert_eq!(state.presence, Some(Presence::Waiting));
        assert_eq!(state.homes.len(), 4);
        let same = snapshot_id(&team, &state);
        assert_eq!(same, snapshot_id(&team, &room_state(&team, false)));
        let mut quiet = team;
        quiet.activity.clear();
        assert_eq!(room_state(&quiet, false).presence, None);
        // A running task an agent opened makes it run.
        assert_eq!(room_state(&quiet, true).presence, Some(Presence::Running));
        assert_ne!(same, snapshot_id(&quiet, &room_state(&quiet, true)));
    }

    #[test]
    fn the_last_line_is_one_short_line() {
        assert_eq!(one_line("  Feito.\n\nAbri o PR  "), "Feito. Abri o PR");
        let long = "a".repeat(200);
        let cut = one_line(&long);
        assert_eq!(cut.chars().count(), LAST_CHARS);
        assert!(cut.ends_with('…'));
    }
}
