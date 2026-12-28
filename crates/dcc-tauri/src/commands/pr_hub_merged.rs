//! The person's own pull requests as the reviewed-search answer lists them,
//! open (`mine`) and merged last (`merged`), each with its task: how a
//! computer without a window learns that a task's pull request merged,
//! with no `gh` of its own. An open one is what ties a pull request to its
//! task before the task is completed and its branch is gone.

use std::cell::RefCell;
use std::collections::HashMap;

use dcc_core::domain::repository::{github_slug, Repository};
use dcc_core::domain::workspace::{Workspace, WorkspaceState};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestHubOwn {
    pub url: String,
    pub number: u32,
    /// `owner/name`
    pub repository: String,
    pub head_branch: String,
    /// None while it is open.
    pub merged_at: Option<String>,
    /// The person's task for it, when DCC has one.
    pub workspace_id: Option<String>,
}

pub fn from_search(answer: &Value) -> Vec<PullRequestHubOwn> {
    ["mine", "merged"]
        .into_iter()
        .filter_map(|search| answer.pointer(&format!("/data/{search}/nodes"))?.as_array())
        .flatten()
        .filter_map(|node| {
            let text = |key: &str| node.get(key).and_then(Value::as_str).map(str::to_string);
            Some(PullRequestHubOwn {
                url: text("url")?,
                number: node.get("number")?.as_u64()? as u32,
                repository: node
                    .pointer("/repository/nameWithOwner")?
                    .as_str()?
                    .to_string(),
                head_branch: text("headRefName")?,
                merged_at: text("mergedAt"),
                workspace_id: None,
            })
        })
        .collect()
}

/// Each one's task: an open one also by the branch its checkout is on; a
/// merged one also by `merged_task`, as it may have opened and merged
/// between two searches. Each checkout's git is read once at most.
pub fn link(db_path: &std::path::Path, own: &mut [PullRequestHubOwn]) {
    use dcc_core::ports::{RepositoryRepo, WorkspaceRepo};
    let Ok(repo) = dcc_infra::db::SqliteWorkspaceRepo::open(db_path) else {
        return;
    };
    let repositories = futures::executor::block_on(repo.list_repositories()).unwrap_or_default();
    let workspaces = futures::executor::block_on(repo.list_workspaces()).unwrap_or_default();
    let read: RefCell<HashMap<String, Option<String>>> = RefCell::default();
    let branch_of = |path: &str| {
        if let Some(branch) = read.borrow().get(path) {
            return branch.clone();
        }
        let branch = dcc_infra::workspace_git::read_branch_and_conflicts(path)
            .ok()
            .and_then(|(branch, _)| branch);
        read.borrow_mut().insert(path.to_string(), branch.clone());
        branch
    };
    for pr in own {
        pr.workspace_id = super::pr_hub_failing::find_task(
            &repositories,
            &workspaces,
            &pr.repository,
            pr.number,
            &pr.head_branch,
            &|path: &str| pr.merged_at.is_none().then(|| branch_of(path)).flatten(),
        )
        .map(|task| task.workspace_id)
        .or_else(|| merged_task(&repositories, &workspaces, pr, &worktree_branch));
    }
}

/// The task a merged pull request came from, completed or not: the one in
/// its own worktree still on that branch, there before the merge (a later
/// task may reuse the branch's name).
fn merged_task(
    repositories: &[Repository],
    workspaces: &[Workspace],
    pr: &PullRequestHubOwn,
    branch_of: &impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let at = |text: &str| chrono::DateTime::parse_from_rfc3339(text).ok();
    let merged_at = at(pr.merged_at.as_deref()?)?;
    let wanted = pr.repository.to_lowercase();
    let repository = repositories.iter().find(|repository| {
        let remote = repository.remote_url.as_deref();
        remote.and_then(github_slug).as_deref() == Some(wanted.as_str())
    })?;
    workspaces
        .iter()
        .filter(|task| {
            task.root_path == repository.root_path
                && task.state != WorkspaceState::Archived
                && at(&task.created_at).is_some_and(|created| created < merged_at)
        })
        .find(|task| {
            let worktree = task.worktree_path.as_deref();
            worktree.and_then(branch_of).as_deref() == Some(pr.head_branch.as_str())
        })
        .map(|task| task.id.0.clone())
}

/// The branch a linked worktree is on, from git's own files: completed
/// tasks add up, and a `git` for each would run at every search.
fn worktree_branch(path: &str) -> Option<String> {
    let path = std::path::Path::new(path);
    let pointer = std::fs::read_to_string(path.join(".git")).ok()?;
    let git_dir = path.join(pointer.strip_prefix("gitdir:")?.trim());
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    Some(head.trim().strip_prefix("ref: refs/heads/")?.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::pr_hub_failing::tests::{repository, workspace};
    use super::*;

    #[test]
    fn open_and_merged_pull_requests_come_from_the_same_answer() {
        let node = |number: u32, merged: Option<&str>| {
            serde_json::json!({
                "url": format!("https://github.com/acme/app/pull/{number}"),
                "number": number, "title": "t", "headRefName": "dcc/x",
                "repository": { "nameWithOwner": "acme/app" }, "mergedAt": merged
            })
        };
        let answer = serde_json::json!({ "data": {
            "mine": { "nodes": [node(7, None)] },
            "merged": { "nodes": [node(6, Some("2026-12-27T10:00:00Z")), {}] }
        } });
        let own = from_search(&answer);
        assert_eq!(own.len(), 2);
        assert_eq!((own[0].number, own[0].merged_at.as_deref()), (7, None));
        assert_eq!(own[1].merged_at.as_deref(), Some("2026-12-27T10:00:00Z"));
        // An answer from before the search had them.
        assert!(from_search(&serde_json::json!({ "data": {} })).is_empty());
    }

    #[test]
    fn one_merged_between_two_searches_finds_its_completed_task() {
        let mut pr = PullRequestHubOwn {
            url: "https://github.com/acme/app/pull/17".into(),
            number: 17,
            repository: "Acme/App".into(),
            head_branch: "dcc/x".into(),
            merged_at: Some("2026-12-27T10:01:31Z".into()),
            workspace_id: None,
        };
        let task = |id: &str, worktree: Option<&str>, created: &str| {
            let mut task = workspace(id, worktree, None);
            task.state = WorkspaceState::Completed;
            task.created_at = created.into();
            task
        };
        let repositories = [repository("/loja", "git@github.com:acme/app.git")];
        let mut tasks = vec![
            // The branch's name used again, after the merge.
            task("later", Some("/wt/x"), "2026-12-27T11:00:00Z"),
            task("no-worktree", None, "2026-12-27T09:00:00Z"),
            task("elsewhere", Some("/wt/y"), "2026-12-27T09:00:00Z"),
            task("its-task", Some("/wt/x"), "2026-12-27T09:00:00.5+00:00"),
        ];
        let branch_of = |path: &str| Some(path.replace("/wt", "dcc"));
        let find = |tasks: &[Workspace], pr: &PullRequestHubOwn| {
            merged_task(&repositories, tasks, pr, &branch_of)
        };
        assert_eq!(find(&tasks, &pr).as_deref(), Some("its-task"));
        tasks[3].state = WorkspaceState::Archived;
        assert_eq!(find(&tasks, &pr), None);
        tasks[3].state = WorkspaceState::Ready;
        assert_eq!(find(&tasks, &pr).as_deref(), Some("its-task"));
        pr.merged_at = None;
        assert_eq!(find(&tasks, &pr), None, "an open one is not merged");
    }

    #[test]
    fn a_worktrees_branch_is_read_from_gits_files() {
        let dir = tempfile::tempdir().unwrap();
        let (main, tree) = (dir.path().join("main"), dir.path().join("tree"));
        std::fs::create_dir(&main).unwrap();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(&main)
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        let tree = tree.to_string_lossy().to_string();
        git(&["worktree", "add", "-q", "-b", "dcc/feat/x", &tree]);
        assert_eq!(worktree_branch(&tree).as_deref(), Some("dcc/feat/x"));
        git(&["-C", &tree, "checkout", "-q", "--detach"]);
        assert_eq!(worktree_branch(&tree), None);
        assert_eq!(worktree_branch("/nowhere"), None);
    }
}
