//! B5: the commit actions of the "Histórico" (cherry-pick, revert, abort,
//! a branch here) for callers without a Tauri `State` (the HTTP API). They
//! run as the checkout's git mutation, so they wait for an agent's edit to
//! the same checkout instead of racing it.

use dcc_core::domain::git_history::{CommitAction, CommitActionOutcome};
use dcc_infra::git_history;

use super::workspace_commands::workspace_mutation_error;
use super::workspace_support::preflight_workspace_root;
use crate::state::WorkspaceCommandState;

fn utf8(root: &std::path::Path) -> Result<&str, String> {
    root.to_str()
        .ok_or_else(|| "workspace path is not valid UTF-8".to_string())
}

async fn checked(state: &WorkspaceCommandState, root: &str) -> Result<String, String> {
    preflight_workspace_root(state, root).await?;
    let root = root.trim();
    if root.is_empty() {
        return Err("workspace_root is empty".to_string());
    }
    Ok(root.to_string())
}

pub async fn commit_action_with_state(
    state: &WorkspaceCommandState,
    workspace_root: &str,
    sha: String,
    action: CommitAction,
) -> Result<CommitActionOutcome, String> {
    let root = checked(state, workspace_root).await?;
    state
        .run_git_workspace_mutation_blocking(&root, move |root| {
            git_history::run_commit_action(utf8(root)?, &sha, action)
        })
        .await
        .map_err(workspace_mutation_error)
}

pub async fn abort_commit_action_with_state(
    state: &WorkspaceCommandState,
    workspace_root: &str,
    action: CommitAction,
) -> Result<(), String> {
    let root = checked(state, workspace_root).await?;
    state
        .run_git_workspace_mutation_blocking(&root, move |root| {
            git_history::abort_commit_action(utf8(root)?, action)
        })
        .await
        .map_err(workspace_mutation_error)
}

pub async fn create_branch_with_state(
    state: &WorkspaceCommandState,
    workspace_root: &str,
    name: String,
    sha: String,
) -> Result<(), String> {
    let root = checked(state, workspace_root).await?;
    state
        .run_git_workspace_mutation_blocking(&root, move |root| {
            git_history::create_branch(utf8(root)?, &name, &sha)
        })
        .await
        .map_err(workspace_mutation_error)
}

/// "Nova tarefa daqui": the new task's worktree moves to the commit.
pub async fn start_at_with_state(
    state: &WorkspaceCommandState,
    workspace_root: &str,
    sha: String,
) -> Result<(), String> {
    let root = checked(state, workspace_root).await?;
    state
        .run_git_workspace_mutation_blocking(&root, move |root| {
            git_history::start_at(utf8(root)?, &sha)
        })
        .await
        .map_err(workspace_mutation_error)
}

/// "Concluir": the resolved cherry-pick or revert makes its commit.
pub async fn finish_commit_action_with_state(
    state: &WorkspaceCommandState,
    workspace_root: &str,
    action: CommitAction,
) -> Result<CommitActionOutcome, String> {
    let root = checked(state, workspace_root).await?;
    state
        .run_git_workspace_mutation_blocking(&root, move |root| {
            git_history::finish_commit_action(utf8(root)?, action)
        })
        .await
        .map_err(workspace_mutation_error)
}
