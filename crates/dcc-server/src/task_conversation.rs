//! What a task's conversation is read from besides its events: its
//! conversations, delegations, task, project and the conversation it opens
//! on. One reading wherever the task lives: this app reads its own database
//! with it, and asks a machine that owns the task for the same reading
//! (`GET /api/v1/tasks/:id/conversation`), as T3's `subscribeThread` sends a
//! thread's snapshot before its events (`docs/PLANO_TAREFAS_NA_MAQUINA.md`).

use std::collections::HashSet;
use std::path::Path;

use dcc_core::domain::attention::SessionActivityInput;
use dcc_core::domain::delegation::Delegation;
use dcc_core::domain::repository::Repository;
use dcc_core::domain::session::{SessionId, WorkspaceSessionSummary};
use dcc_core::domain::session_choice::choose_session;
use dcc_core::domain::usage::SessionTurnUsage;
use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};
use dcc_core::domain::workspace_bundle::WorkspaceBundleSummary;
use dcc_core::ports::{
    DelegationRepo, RepositoryRepo, SessionRepo, UsageRepo, WorkspaceBundleRepo, WorkspaceRepo,
};
use dcc_infra::db::{SqliteSessionRepo, SqliteWorkspaceRepo, TaskIssue};
use futures::executor::block_on;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskConversation {
    /// Where the conversation lives: the task, or a child's own worktree's
    /// task when one of its conversations was asked for.
    pub workspace_id: String,
    /// The issue the task started from.
    pub issue: Option<TaskIssue>,
    pub summaries: Vec<WorkspaceSessionSummary>,
    pub delegations: Vec<Delegation>,
    /// Delegated conversations that run in a task of their own.
    pub new_task_children: Vec<WorkspaceSessionSummary>,
    pub workspace: Option<Workspace>,
    /// The task's project.
    pub repository: Option<Repository>,
    /// The task's bundle, when it leads a multi-project task.
    pub bundle: Option<WorkspaceBundleSummary>,
    /// The first of the task's ports; none once it is finished.
    pub port: Option<u16>,
    /// The conversation it opens on.
    pub session: Option<String>,
    /// That conversation's tokens by turn, read while no turn runs.
    pub turn_usage: Option<Vec<SessionTurnUsage>>,
    /// "Continuar sozinho se o limite acabar" where the task runs.
    pub auto_resume: bool,
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// The task's reading from the database at `db_path`; `wanted` is a
/// conversation asked for by id.
pub fn read(
    db_path: &Path,
    task_id: &str,
    wanted: Option<&str>,
) -> Result<TaskConversation, String> {
    let mut read = TaskConversation {
        workspace_id: task_id.to_string(),
        ..TaskConversation::default()
    };
    if !db_path.exists() {
        return Ok(read);
    }
    let sessions = SqliteSessionRepo::open_read_only(db_path).map_err(text)?;
    read.issue = sessions.task_issue(task_id).ok().flatten();
    let mut workspace = WorkspaceId(task_id.to_string());
    let mut summaries = sessions.list_workspace_sessions(&workspace).map_err(text)?;
    // A child's conversation can live in its own worktree's task.
    if let Some(wanted) = wanted {
        if !summaries
            .iter()
            .any(|summary| summary.session.id.0 == wanted)
        {
            if let Some(session) =
                block_on(sessions.get_session(&SessionId(wanted.to_string()))).map_err(text)?
            {
                workspace = session.workspace_id;
                summaries = sessions.list_workspace_sessions(&workspace).map_err(text)?;
            }
        }
    }
    let delegations = block_on(sessions.list_delegations(Some(&workspace), None)).map_err(text)?;
    let delegated: HashSet<String> = delegations
        .iter()
        .filter_map(|delegation| delegation.child_session_id.as_ref().map(|id| id.0.clone()))
        .collect();
    read.new_task_children = new_task_children(&sessions, &delegations);
    let chosen = wanted
        .and_then(|id| {
            summaries
                .iter()
                .find(|summary| summary.session.id.0 == id && summary.thread.archived_at.is_none())
        })
        .or_else(|| {
            choose_session(&summaries, &delegated, |id| {
                sessions
                    .load_session_agent(&SessionId(id.to_string()))
                    .ok()
                    .flatten()
                    .is_some_and(|agent| {
                        agent.preset.as_deref() == Some(dcc_core::domain::agent::REVIEWER_PRESET)
                    })
            })
        });
    if let Some(chosen) = chosen {
        read.session = Some(chosen.session.id.0.clone());
        if !SessionActivityInput::from_summary(chosen).is_running() {
            read.turn_usage =
                Some(block_on(sessions.list_session_turn_usage(&chosen.session.id)).map_err(text)?);
        }
    }
    let workspaces = SqliteWorkspaceRepo::open(db_path).map_err(text)?;
    let record = block_on(workspaces.get_workspace(&workspace)).map_err(text)?;
    if let Some(record) = &record {
        read.repository = block_on(workspaces.list_repositories())
            .map_err(text)?
            .into_iter()
            .find(|repository| repository.root_path == record.root_path);
        read.bundle =
            block_on(workspaces.get_workspace_bundle_for_workspace(&record.id)).map_err(text)?;
        read.port = task_port(&workspaces, record);
    }
    read.workspace = record;
    read.workspace_id = workspace.0;
    read.summaries = summaries;
    read.delegations = delegations;
    read.auto_resume = db_path
        .parent()
        .is_some_and(|dir| dcc_infra::usage_limit_settings::load_settings(dir).auto_resume);
    Ok(read)
}

/// The summaries of delegated conversations that run in a task of their own.
fn new_task_children(
    sessions: &SqliteSessionRepo,
    delegations: &[Delegation],
) -> Vec<WorkspaceSessionSummary> {
    delegations
        .iter()
        .filter_map(|delegation| {
            let task = delegation.budget.new_task.as_ref()?.workspace_id.clone()?;
            let child = delegation.child_session_id.as_ref()?;
            sessions
                .list_workspace_sessions(&WorkspaceId(task))
                .ok()?
                .into_iter()
                .find(|summary| summary.session.id == *child)
        })
        .collect()
}

/// The task's port block, taken now if it has none: what its terminals and
/// agents get anyway. A finished task takes none.
fn task_port(workspaces: &SqliteWorkspaceRepo, record: &Workspace) -> Option<u16> {
    if matches!(
        record.state,
        WorkspaceState::Completed | WorkspaceState::Archived
    ) {
        return None;
    }
    workspaces.workspace_port_base(&record.id).ok()
}
