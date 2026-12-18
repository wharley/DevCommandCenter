//! What the app shows of a task's checkout, read on the computer that has
//! it: its files, the task with its pull request and delivery rules, and
//! the projects of a task with more than one. The app reads its own tasks
//! here directly; a paired desktop asks the server of the machine that has
//! the task (`dcc_server::http_api::git_checkout`). One reader for both, so
//! a machine's task shows what a local one does.

use std::path::Path;

use dcc_core::domain::workspace::{Workspace, WorkspaceId};
use dcc_core::domain::workspace_git::WorkspacePrStatusOutput;
use dcc_core::domain::workspace_recap::RecapDeliveryPolicy;
use dcc_core::ports::{RepositoryRepo, WorkspaceBundleRepo, WorkspaceRepo};
use serde::{Deserialize, Serialize};

use crate::db::SqliteWorkspaceRepo;

/// The checkout's files: tracked and new, then the ignored ones outside
/// ignored folders (`.env`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutFiles {
    pub tracked: Vec<String>,
    pub ignored: Vec<String>,
}

pub fn files(root: &str) -> Result<CheckoutFiles, String> {
    Ok(CheckoutFiles {
        tracked: crate::workspace_git::git_tracked_files(root)?,
        ignored: crate::workspace_git::git_ignored_files(root)?,
    })
}

/// The task at a checkout, its pull request and the project's delivery
/// rules with how many checks run before a merge.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CheckoutDelivery {
    pub task: Option<Workspace>,
    /// `None` when the forge could not be read.
    pub pull_request: Option<WorkspacePrStatusOutput>,
    pub policy: Option<(RecapDeliveryPolicy, i64)>,
}

/// Runs `gh`/`glab` several times. Not inside a `block_on`: the forge's
/// context blocks on its own futures.
pub async fn delivery(db_path: &Path, root: &str, branch: Option<String>) -> CheckoutDelivery {
    let task = match SqliteWorkspaceRepo::open(db_path) {
        Ok(repo) => crate::workspace_git::find_workspace_by_root(&repo, root)
            .await
            .ok()
            .flatten(),
        Err(_) => None,
    };
    let pull_request = crate::workspace_git::workspace_pr_status(db_path, root, branch, None)
        .await
        .ok();
    CheckoutDelivery {
        task,
        pull_request,
        policy: delivery_policy(root),
    }
}

/// The project's delivery rules; none without a readable `.dcc.toml`.
fn delivery_policy(root: &str) -> Option<(RecapDeliveryPolicy, i64)> {
    let config = crate::git::read_workspace_automation_config(Path::new(root)).ok()??;
    let policy = config.delivery_policy;
    Some((
        RecapDeliveryPolicy {
            minimum_approvals: i64::from(policy.minimum_approvals),
            require_pipeline: policy.require_pipeline,
            require_resolved_discussions: policy.require_resolved_discussions,
            require_current_base: policy.require_current_base,
            require_before_merge_checks: policy.require_before_merge_checks,
        },
        config.before_merge.len() as i64,
    ))
}

/// `selectedBundleMembers` with `repositoryDisplayName`: every project of a
/// multi-project task (task id, name), in the bundle's order; empty for a
/// single project.
pub async fn projects(db_path: &Path, task: &str) -> Vec<(String, String)> {
    let Ok(repo) = SqliteWorkspaceRepo::open(db_path) else {
        return Vec::new();
    };
    let Ok(Some(mut bundle)) = repo
        .get_workspace_bundle_for_workspace(&WorkspaceId(task.to_string()))
        .await
    else {
        return Vec::new();
    };
    bundle.members.sort_by_key(|member| member.position);
    let repositories = repo.list_repositories().await.unwrap_or_default();
    let mut found = Vec::new();
    for member in &bundle.members {
        let Ok(Some(workspace)) = repo.get_workspace(&member.workspace_id).await else {
            continue;
        };
        let root = workspace.root_path.trim();
        let name = match repositories
            .iter()
            .find(|repository| repository.root_path.trim() == root)
        {
            Some(repository) => [repository.display_name.as_deref(), Some(&repository.name)]
                .into_iter()
                .flatten()
                .map(str::trim)
                .find(|name| !name.is_empty())
                .map_or_else(|| folder_name(root), str::to_string),
            None => workspace.name.clone().unwrap_or_default(),
        };
        found.push((member.workspace_id.0.clone(), name));
    }
    found
}

fn folder_name(root: &str) -> String {
    Path::new(root)
        .file_name()
        .map(|leaf| leaf.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Project".to_string())
}
