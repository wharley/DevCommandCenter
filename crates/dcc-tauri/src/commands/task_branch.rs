//! The branch a task's first push creates, when its worktree is still on a
//! detached HEAD: named after the task and free both here and on the
//! remote, where another task (of this or of another machine, already
//! merged or not) may have left one with the same name.
use std::collections::HashSet;
use std::path::Path;

use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::ports::WorkspaceBundleRepo;
use dcc_infra::db::SqliteWorkspaceRepo;

use super::issue_hub::{issue_branch, workspace_id_at};
use super::workspace_support::{
    ensure_pushable_branch, preferred_workspace_branch_name, resolve_current_commit_sha,
    resolve_default_remote_name, run_git_network_output_with_workspace_auth,
};

/// Its issue's, else from the task's name. A project of a multi-project
/// task is itself named after the project, the same in every task: the name
/// that tells them apart is the task's.
pub async fn preferred(
    db_path: &Path,
    workspace_id: Option<&str>,
    title: Option<&str>,
) -> Option<String> {
    if let Some(id) = workspace_id {
        if let Some(branch) = issue_branch(db_path, id) {
            return Some(branch);
        }
        if let Some(branch) =
            preferred_workspace_branch_name(task_name(db_path, id).await.as_deref())
        {
            return Some(branch);
        }
    }
    preferred_workspace_branch_name(title)
}

/// `preferred`, for who only knows the task's root.
pub async fn preferred_at(db_path: &Path, root: &str, title: Option<&str>) -> Option<String> {
    let id = workspace_id_at(db_path, root).await;
    preferred(db_path, id.as_deref(), title).await
}

/// The name of the multi-project task this project is in.
async fn task_name(db_path: &Path, workspace_id: &str) -> Option<String> {
    let repo = SqliteWorkspaceRepo::open(db_path).ok()?;
    let task = repo
        .get_workspace_bundle_for_workspace(&WorkspaceId(workspace_id.to_string()))
        .await
        .ok()
        .flatten()?;
    Some(task.bundle.name)
}

/// The branch the checkout is on, created when it has none of its own.
pub(crate) fn ensure(
    db_path: &Path,
    root: &str,
    protected_branch: Option<&str>,
    preferred_branch: Option<&str>,
    forge_login: Option<&str>,
) -> Result<String, String> {
    ensure_pushable_branch(root, protected_branch, preferred_branch, &|name| {
        on_remote(db_path, root, name, forge_login)
    })
}

/// The remote's branches called `name` or `name-…`. One at the very commit
/// of the checkout is its own, sent by hand. Without an answer from the
/// remote there is nothing to avoid: the push says what is wrong.
fn on_remote(db_path: &Path, root: &str, name: &str, forge_login: Option<&str>) -> HashSet<String> {
    let Ok(remote) = resolve_default_remote_name(root) else {
        return HashSet::new();
    };
    let (exact, numbered) = (format!("refs/heads/{name}"), format!("refs/heads/{name}-*"));
    let args = ["ls-remote", &remote, &exact, &numbered];
    let head = resolve_current_commit_sha(root).ok().flatten();
    run_git_network_output_with_workspace_auth(db_path, root, &args, forge_login)
        .ok()
        .filter(|output| output.status.success())
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .filter(|(sha, _)| head.as_deref() != Some(*sha))
                .filter_map(|(_, name)| name.strip_prefix("refs/heads/").map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(root: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}");
    }

    #[test]
    fn a_projects_branch_is_named_after_its_task() {
        let dir = tempfile::tempdir().unwrap();
        crate::commands::task_projects::tests::repo(dir.path());
        let db = dir.path().join("dcc.sqlite");
        let name = |id, title| futures::executor::block_on(preferred(&db, Some(id), Some(title)));
        assert_eq!(name("web", "loja-web").as_deref(), Some("dcc/frete"));
        assert_eq!(name("only", "Site novo").as_deref(), Some("dcc/site-novo"));
    }

    #[test]
    fn a_name_another_task_left_on_the_remote_is_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, root) = (dir.path().join("remote.git"), dir.path().join("work"));
        git(
            dir.path(),
            &["init", "-q", "--bare", remote.to_str().unwrap()],
        );
        git(
            dir.path(),
            &["init", "-q", "-b", "main", root.to_str().unwrap()],
        );
        for args in [
            &["remote", "add", "origin", remote.to_str().unwrap()][..],
            &["commit", "-q", "--allow-empty", "-m", "another task's"],
            &["push", "-q", "origin", "HEAD:refs/heads/dcc/checkout"],
            &["commit", "-q", "--allow-empty", "-m", "this one's"],
            &["push", "-q", "origin", "HEAD:refs/heads/dcc/mine"],
            &["checkout", "-q", "--detach"],
            &["update-ref", "-d", "refs/remotes/origin/dcc/checkout"],
        ] {
            git(&root, args);
        }
        let db = dir.path().join("dcc.db");
        let ensure = |name: &str| {
            ensure(&db, root.to_str().unwrap(), Some("main"), Some(name), None).unwrap()
        };
        assert_eq!(ensure("dcc/checkout"), "dcc/checkout-2");
        assert_eq!(ensure("dcc/other"), "dcc/checkout-2", "it has one already");
        git(&root, &["checkout", "-q", "--detach"]);
        assert_eq!(ensure("dcc/mine"), "dcc/mine", "sent from here by hand");
    }
}
