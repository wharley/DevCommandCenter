//! What the task list is read from: the tasks, their projects, bundles and
//! conversations. One reading wherever tasks live: this app reads its own
//! database with it, and asks each paired machine for the same reading
//! (`GET /api/v1/task-list`), as Superset's `workspace.list` asks each host
//! (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F3).

use std::collections::HashMap;
use std::path::Path;

use dcc_core::domain::agent::{ResidentAgent, ReviewerPresetText};
use dcc_core::domain::delegation::Delegation;
use dcc_core::domain::repository::Repository;
use dcc_core::domain::session::WorkspaceSessionSummary;
use dcc_core::domain::workspace::Workspace;
use dcc_core::domain::workspace_bundle::WorkspaceBundleSummary;
use dcc_core::ports::{DelegationRepo, RepositoryRepo, WorkspaceBundleRepo, WorkspaceRepo};
use dcc_infra::always_on::Shown;
use dcc_infra::db::{AgentSessionBinding, SqliteSessionRepo, SqliteWorkspaceRepo, TaskIssue};
use futures::executor::block_on;
use serde::{Deserialize, Serialize};

use crate::team_care::TeamCare;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskList {
    pub workspaces: Vec<Workspace>,
    /// The folders each task brings along, by task id.
    pub context_folders: HashMap<String, Vec<String>>,
    pub repositories: Vec<Repository>,
    /// The folders each project links, by repository id.
    pub linked_folders: HashMap<String, Vec<String>>,
    pub bundles: Vec<WorkspaceBundleSummary>,
    /// Each task's conversations, by task id.
    pub sessions: HashMap<String, Vec<WorkspaceSessionSummary>>,
    pub delegations: Vec<Delegation>,
    pub issues: Vec<TaskIssue>,
    /// Which agent runs each conversation that is one's (a DCC older than
    /// this leaves it out).
    #[serde(default)]
    pub agent_sessions: Vec<TaskAgentSession>,
    /// The agents that live on this computer, an agent only called into a
    /// task here left out; none from a DCC older than this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<Vec<ResidentAgent>>,
    /// What goes with the team; none from a DCC older than this, whose
    /// agents are only talked to from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub care: Option<TeamCare>,
    /// The tunnels and services this machine keeps up for its tasks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub always_on: Vec<Shown>,
}

/// A conversation an agent runs, and what built-in agent it is, if one:
/// another DCC's Reviewer is the Reviewer under another id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskAgentSession {
    #[serde(flatten)]
    pub binding: AgentSessionBinding,
    #[serde(default)]
    pub preset: Option<String>,
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// The list as the database at `db_path` has it.
pub fn read(db_path: &Path) -> Result<TaskList, String> {
    if !db_path.exists() {
        return Ok(TaskList::default());
    }
    let workspaces = SqliteWorkspaceRepo::open(db_path).map_err(text)?;
    let sessions = SqliteSessionRepo::open_read_only(db_path).map_err(text)?;
    let tasks = block_on(workspaces.list_workspaces()).map_err(text)?;
    let mut by_task = HashMap::new();
    for task in &tasks {
        by_task.insert(
            task.id.0.clone(),
            sessions.list_workspace_sessions(&task.id).map_err(text)?,
        );
    }
    let team = sessions
        .list_stored_resident_agents(&ReviewerPresetText::default())
        .map_err(text)?;
    Ok(TaskList {
        care: Some(crate::team_care::read(db_path, &sessions, &team)?),
        context_folders: workspaces
            .list_workspace_context_folders()
            .map_err(text)?
            .into_iter()
            .map(|(id, folders)| (id.0, folders))
            .collect(),
        repositories: block_on(workspaces.list_repositories()).map_err(text)?,
        linked_folders: workspaces
            .list_repository_linked_folders()
            .map_err(text)?
            .into_iter()
            .map(|(id, folders)| (id.0, folders))
            .collect(),
        bundles: block_on(workspaces.list_workspace_bundles()).map_err(text)?,
        sessions: by_task,
        delegations: block_on(sessions.list_delegations(None, None)).map_err(text)?,
        issues: sessions.task_issues().map_err(text)?,
        agent_sessions: agent_sessions(&sessions)?,
        team: Some(team),
        always_on: dcc_infra::always_on::shown(),
        workspaces: tasks,
    })
}

fn agent_sessions(sessions: &SqliteSessionRepo) -> Result<Vec<TaskAgentSession>, String> {
    let mut presets: HashMap<String, Option<String>> = HashMap::new();
    sessions
        .list_agent_session_bindings()
        .map_err(text)?
        .into_iter()
        .map(|binding| {
            let preset = match presets.get(&binding.agent_id) {
                Some(preset) => preset.clone(),
                None => {
                    let preset = sessions
                        .load_resident_agent(&binding.agent_id)
                        .map_err(text)?
                        .and_then(|agent| agent.preset);
                    presets.insert(binding.agent_id.clone(), preset.clone());
                    preset
                }
            };
            Ok(TaskAgentSession { binding, preset })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_listed_without_a_database() {
        let read = read(Path::new("/nowhere/database.sqlite")).unwrap();
        assert!(read.workspaces.is_empty());
    }

    #[test]
    fn a_list_from_an_older_dcc_has_no_agent_conversations() {
        let mut list = serde_json::to_value(TaskList::default()).unwrap();
        assert!(list
            .as_object_mut()
            .unwrap()
            .remove("agentSessions")
            .is_some());
        let list: TaskList = serde_json::from_value(list).unwrap();
        assert!(list.agent_sessions.is_empty());
        // Not an empty team: whoever reads it knows that DCC says nothing.
        assert!(list.team.is_none());
    }

    #[test]
    fn the_team_of_this_computer_goes_with_its_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("database.sqlite");
        SqliteWorkspaceRepo::open(&db).unwrap();
        SqliteSessionRepo::open(&db)
            .unwrap()
            .ensure_house_team()
            .unwrap();
        let list = serde_json::to_vec(&read(&db).unwrap()).unwrap();
        let list: TaskList = serde_json::from_slice(&list).unwrap();
        let presets: Vec<_> = list
            .team
            .unwrap()
            .into_iter()
            .map(|agent| agent.preset)
            .collect();
        assert_eq!(presets, [Some("guide".into()), Some("reviewer".into())]);
    }
}
