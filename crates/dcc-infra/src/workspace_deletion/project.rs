//! Removing a project from DCC with its tasks; its folder on disk stays,
//! unless DCC cloned it for a consultation (`consult`).
//!
//! Everything that can refuse is asked first ([`project_tasks`]), so a
//! refusal leaves the project whole: an agent at work, a task of another
//! project that also works in this one, a child task's edits that never
//! reached its parent, an undo still open.

use std::collections::BTreeSet;
use std::path::Path;

use dcc_core::domain::repository::RepositoryId;
use dcc_core::domain::workspace::{Workspace, WorkspaceId};
use dcc_core::ports::{RepositoryRepo, WorkspaceBundleRepo, WorkspaceRepo};

use super::delegation::UNAPPLIED_DELEGATION_EDITS;
use super::{
    cleanup_delegation_worktrees, cleanup_workspace_files, cleanup_workspace_session_records,
    consult, delete_workspace_bundle, ensure_workspace_history_deletable,
    unapplied_delegation_edits, DeleteBundleRequest, DeletionRuntime,
};
use crate::db::{SqliteSessionRepo, SqliteWorkspaceRepo};

/// An agent is working in one of the project's tasks.
pub const PROJECT_BUSY: &str = "project_busy";
/// Tasks of another project work in this one too (`: ` + their names, JSON).
pub const PROJECT_IN_OTHER_TASKS: &str = "project_in_other_tasks: ";

/// What goes with a project.
struct Leaving {
    /// The multi-project tasks that are this project's: they go whole.
    bundles: Vec<String>,
    /// Every checkout that goes, those tasks' other projects' included.
    workspaces: Vec<Workspace>,
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

fn in_project(workspace: &Workspace, root: &str) -> bool {
    workspace.root_path.trim() == root
}

async fn project_root(repo: &SqliteWorkspaceRepo, id: &RepositoryId) -> Result<String, String> {
    Ok(repo
        .get_repository(id)
        .await
        .map_err(text)?
        .map(|repository| repository.root_path.trim().to_string())
        .filter(|root| !root.is_empty())
        .unwrap_or_else(|| id.0.trim().to_string()))
}

async fn leaving(repo: &SqliteWorkspaceRepo, root: &str) -> Result<Leaving, String> {
    let all = repo.list_workspaces().await.map_err(text)?;
    let ours: BTreeSet<String> = all
        .iter()
        .filter(|workspace| in_project(workspace, root))
        .map(|workspace| workspace.id.0.clone())
        .collect();
    let mut going = ours.clone();
    let mut bundles = Vec::new();
    let mut others = Vec::new();
    for summary in repo.list_workspace_bundles().await.map_err(text)? {
        if !summary
            .members
            .iter()
            .any(|member| ours.contains(&member.workspace_id.0))
        {
            continue;
        }
        if !ours.contains(&summary.bundle.primary_workspace_id.0) {
            others.push(summary.bundle.name);
            continue;
        }
        bundles.push(summary.bundle.id.0);
        going.extend(
            summary
                .members
                .into_iter()
                .filter(|member| member.created_for_bundle)
                .map(|member| member.workspace_id.0),
        );
    }
    if !others.is_empty() {
        return Err(format!(
            "{PROJECT_IN_OTHER_TASKS}{}",
            serde_json::to_string(&others).map_err(text)?
        ));
    }
    Ok(Leaving {
        bundles,
        workspaces: all
            .into_iter()
            .filter(|workspace| going.contains(&workspace.id.0))
            .collect(),
    })
}

async fn checked<R: DeletionRuntime>(
    runtime: &R,
    repo: &SqliteWorkspaceRepo,
    session_repo: &SqliteSessionRepo,
    root: &str,
) -> Result<Leaving, String> {
    let leaving = leaving(repo, root).await?;
    if runtime.any_running(&ids(&leaving.workspaces)).await? {
        return Err(PROJECT_BUSY.to_string());
    }
    ensure_workspace_history_deletable(session_repo, &leaving.workspaces)?;
    let mut pending = Vec::new();
    for workspace in &leaving.workspaces {
        pending.extend(unapplied_delegation_edits(session_repo, workspace).await?);
    }
    if !pending.is_empty() {
        return Err(format!(
            "{UNAPPLIED_DELEGATION_EDITS}{}",
            serde_json::to_string(&pending).map_err(text)?
        ));
    }
    Ok(leaving)
}

fn ids(workspaces: &[Workspace]) -> Vec<WorkspaceId> {
    workspaces
        .iter()
        .map(|workspace| workspace.id.clone())
        .collect()
}

/// The checkouts that go with the project, or why it cannot be removed now.
/// Changes nothing.
pub async fn project_tasks<R: DeletionRuntime>(
    runtime: &R,
    id: &RepositoryId,
) -> Result<Vec<WorkspaceId>, String> {
    let repo = SqliteWorkspaceRepo::open(runtime.db_path()).map_err(text)?;
    let session_repo = SqliteSessionRepo::open(runtime.db_path()).map_err(text)?;
    let root = project_root(&repo, id).await?;
    let leaving = checked(runtime, &repo, &session_repo, &root).await?;
    Ok(ids(&leaving.workspaces))
}

/// Removes the project and its tasks. A project already gone is no error.
pub async fn remove_project<R: DeletionRuntime>(
    runtime: &R,
    id: &RepositoryId,
) -> Result<(), String> {
    let repo = SqliteWorkspaceRepo::open(runtime.db_path()).map_err(text)?;
    let session_repo = SqliteSessionRepo::open(runtime.db_path()).map_err(text)?;
    let root = project_root(&repo, id).await?;
    let leaving = checked(runtime, &repo, &session_repo, &root).await?;
    // As deleting one task: nothing said in them is erased before it
    // reached the memory.
    runtime
        .checkpoint_memory(&ids(&leaving.workspaces))
        .await
        .map_err(|error| format!("memory export must finish before deleting this task: {error}"))?;
    for bundle_id in leaving.bundles {
        delete_workspace_bundle(
            runtime,
            DeleteBundleRequest {
                bundle_id,
                ..DeleteBundleRequest::default()
            },
        )
        .await?;
    }
    delete_repository_with_workspaces(runtime, &repo, &session_repo, id)
        .await
        .map(drop)
}

/// The project's own checkouts and its row, once nothing holds them.
pub(super) async fn delete_repository_with_workspaces<R: DeletionRuntime>(
    runtime: &R,
    repo: &SqliteWorkspaceRepo,
    session_repo: &SqliteSessionRepo,
    id: &RepositoryId,
) -> Result<Vec<Workspace>, String> {
    let root = project_root(repo, id).await?;
    let mut workspaces = repo
        .list_workspaces()
        .await
        .map_err(text)?
        .into_iter()
        .filter(|workspace| in_project(workspace, &root))
        .collect::<Vec<_>>();
    // The deepest folder first.
    workspaces.sort_unstable_by_key(|workspace| {
        std::cmp::Reverse(
            workspace
                .worktree_path
                .as_deref()
                .map(|path| Path::new(path).components().count())
                .unwrap_or_default(),
        )
    });

    ensure_workspace_history_deletable(session_repo, &workspaces)?;
    for workspace in &workspaces {
        cleanup_delegation_worktrees(runtime, session_repo, workspace, false).await?;
        cleanup_workspace_files(workspace)?;
    }
    cleanup_workspace_session_records(session_repo, &workspaces, runtime.db_path()).await?;
    repo.delete_repository(id).await.map_err(text)?;
    consult::remove_folder(&root);
    Ok(workspaces)
}

#[cfg(test)]
#[path = "project_tests.rs"]
pub(super) mod tests;
