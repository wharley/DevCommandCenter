//! What the task list is read from: the tasks, their projects, bundles and
//! conversations. One reading wherever tasks live: this app reads its own
//! database with it, and asks each paired machine for the same reading
//! (`GET /api/v1/task-list`), as Superset's `workspace.list` asks each host
//! (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F3).

use std::collections::HashMap;
use std::path::Path;

use dcc_core::domain::delegation::Delegation;
use dcc_core::domain::repository::Repository;
use dcc_core::domain::session::WorkspaceSessionSummary;
use dcc_core::domain::workspace::Workspace;
use dcc_core::domain::workspace_bundle::WorkspaceBundleSummary;
use dcc_core::ports::{DelegationRepo, RepositoryRepo, WorkspaceBundleRepo, WorkspaceRepo};
use dcc_infra::db::{SqliteSessionRepo, SqliteWorkspaceRepo, TaskIssue};
use futures::executor::block_on;
use serde::{Deserialize, Serialize};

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
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// The list as the database at `db_path` has it. A task copied here from a
/// machine is left out: its machine answers for it (until the copy goes, F6).
pub fn read(db_path: &Path) -> Result<TaskList, String> {
    if !db_path.exists() {
        return Ok(TaskList::default());
    }
    let workspaces = SqliteWorkspaceRepo::open(db_path).map_err(text)?;
    let sessions = SqliteSessionRepo::open_read_only(db_path).map_err(text)?;
    let tasks: Vec<Workspace> = block_on(workspaces.list_workspaces())
        .map_err(text)?
        .into_iter()
        .filter(|workspace| !is_copied(&workspace.root_path))
        .collect();
    let mut by_task = HashMap::new();
    for task in &tasks {
        by_task.insert(
            task.id.0.clone(),
            sessions.list_workspace_sessions(&task.id).map_err(text)?,
        );
    }
    Ok(TaskList {
        context_folders: workspaces
            .list_workspace_context_folders()
            .map_err(text)?
            .into_iter()
            .map(|(id, folders)| (id.0, folders))
            .collect(),
        repositories: block_on(workspaces.list_repositories())
            .map_err(text)?
            .into_iter()
            .filter(|repository| !is_copied(&repository.root_path))
            .collect(),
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
        workspaces: tasks,
    })
}

fn is_copied(path: &str) -> bool {
    path.starts_with(crate::machine_mirror::MACHINE_PATH_SCHEME)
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
    fn a_task_copied_from_a_machine_is_its_machines_to_list() {
        assert!(is_copied("dcc-machine://m-1/home/dcc/repo"));
        assert!(!is_copied("/Users/me/repo"));
    }
}
