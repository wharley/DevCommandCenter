//! A task's git reads, in one place for both kinds of task:
//! - a task of this Mac is read from its disk, as it always was;
//! - a task of a machine is asked of that machine's server.
//!
//! This is Orca's `runtime-git-status-client.ts` (`getRuntimeGitHistory`:
//! local reads the worktree, a remote one calls `git.history` on its
//! runtime). No screen picks the path itself.

use dcc_core::domain::git_history::{Blame, CommitDetail, CommitFileTexts, LogPage, LogQuery};
use dcc_core::domain::project_rules::ProjectRule;
use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};
use super::task_place::TaskPlace;

/// What the "Histórico" tab reads besides the log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryPlace {
    pub head: Option<String>,
    /// The branch out; `HEAD` when detached.
    pub branch: Option<String>,
    /// `(branch, folder)` of each worktree of the project.
    pub worktrees: Vec<(String, String)>,
    pub ahead: Option<usize>,
}

fn machine(place: &TaskPlace) -> Result<DesktopApi, String> {
    place
        .machine_api()
        .ok_or_else(|| "DCC não está respondendo neste Mac.".to_string())
}

fn said(error: ApiError) -> String {
    error.to_string()
}

pub fn log(place: &TaskPlace, query: &LogQuery) -> Result<LogPage, String> {
    match place.local_root() {
        Some(root) => dcc_infra::git_history::read_log(root, query),
        None => machine(place)?.git_log(&place.root, query).map_err(said),
    }
}

pub fn history_place(place: &TaskPlace, base: Option<&str>) -> HistoryPlace {
    match place.local_root() {
        Some(root) => HistoryPlace {
            head: dcc_infra::git_history::read_head(root),
            branch: dcc_infra::workspace_git::resolve_current_branch_name(root).ok(),
            worktrees: dcc_infra::git_history::worktree_branches(root),
            ahead: base.and_then(|base| dcc_infra::git_history::commits_ahead(root, base)),
        },
        // A machine that does not answer leaves the list as it was read.
        None => machine(place)
            .ok()
            .and_then(|api| api.git_history_place(&place.root, base).ok())
            .unwrap_or_default(),
    }
}

/// Where HEAD is; on a machine, the same read as the rest of the place.
pub fn head(place: &TaskPlace) -> Option<String> {
    match place.local_root() {
        Some(root) => dcc_infra::git_history::read_head(root),
        None => history_place(place, None).head,
    }
}

/// The commit and its page on the forge, when the checkout's remote has one.
pub fn commit(place: &TaskPlace, sha: &str) -> Result<(CommitDetail, Option<String>), String> {
    match place.local_root() {
        Some(root) => Ok((
            dcc_infra::git_history::read_commit(root, sha)?,
            dcc_infra::git_history::commit_web_url(root, sha),
        )),
        None => machine(place)?.git_commit(&place.root, sha).map_err(said),
    }
}

/// The files git lists in the checkout (⌘P, the palette, `@` mentions).
pub fn tracked_files(place: &TaskPlace) -> Result<Vec<String>, String> {
    match place.local_root() {
        Some(root) => dcc_infra::workspace_git::git_tracked_files(root),
        None => {
            let task = place.task.as_deref().ok_or("sem a tarefa para perguntar")?;
            machine(place)?
                .remote_tree(task)
                .map(|tree| tree.tracked)
                .map_err(said)
        }
    }
}

/// What the end-of-turn rules check reads: the project's rules and the
/// files not committed. `None` when the checkout cannot be read.
pub fn rules_inputs(
    place: &TaskPlace,
    project_root: &str,
) -> Option<(Vec<ProjectRule>, Vec<String>)> {
    let Some(root) = place.local_root() else {
        #[derive(Deserialize)]
        struct Answer {
            rules: Vec<ProjectRule>,
            present: Vec<String>,
        }
        let answer = machine(place)
            .ok()?
            .post(
                "/api/v1/rules/checkout",
                &json!({ "workspaceRoot": place.root }),
            )
            .ok()?;
        let answer: Answer = serde_json::from_value(answer).ok()?;
        return Some((answer.rules, answer.present));
    };
    let source = dcc_infra::project_rules::rules_source(root, project_root);
    let rules = dcc_infra::project_rules::load_rules(source);
    let status = dcc_infra::workspace_git::read_rail_git_status(root).ok()?;
    let present = status
        .staged
        .iter()
        .chain(&status.unstaged)
        .map(|entry| entry.path.clone())
        .collect();
    Some((rules, present))
}

/// The base and each file of the branch with its status.
pub type BranchDiff = (Option<String>, Vec<(String, String)>);

/// What the task's branch has over its base, as
/// `workspace_git_branch_diff` reads it here.
pub fn branch_diff(place: &TaskPlace, db_path: &std::path::Path) -> Result<BranchDiff, String> {
    match place.local_root() {
        Some(root) => {
            let diff = futures::executor::block_on(
                dcc_infra::workspace_git::workspace_git_branch_diff(db_path, root),
            )?;
            let files = diff
                .changes
                .into_iter()
                .map(|entry| (entry.path, entry.status))
                .collect();
            Ok((diff.base_branch, files))
        }
        None => {
            let task = place.task.as_deref().ok_or("sem a tarefa para perguntar")?;
            let read = machine(place)?.remote_changes(task).map_err(said)?;
            let files = read
                .branch_changes
                .into_iter()
                .map(|change| (change.path, change.status))
                .collect();
            Ok((
                Some(read.base_branch).filter(|base| !base.is_empty()),
                files,
            ))
        }
    }
}

/// Authors' pictures by commit (GitHub only; none elsewhere).
pub fn avatars(place: &TaskPlace, shas: &[String]) -> std::collections::HashMap<String, String> {
    match place.local_root() {
        Some(root) => dcc_infra::git_history::commit_avatars(root, shas).unwrap_or_default(),
        None => machine(place)
            .ok()
            .and_then(|api| {
                api.post(
                    "/api/v1/git/history/avatars",
                    &json!({ "workspaceRoot": place.root, "shas": shas }),
                )
                .ok()
            })
            .and_then(|answer| serde_json::from_value(answer).ok())
            .unwrap_or_default(),
    }
}

/// Files with uncommitted work ("há N mudanças não commitadas").
pub fn uncommitted_count(place: &TaskPlace) -> usize {
    match place.local_root() {
        Some(root) => dcc_infra::workspace_git::read_workspace_git_status(root)
            .map(|status| {
                status
                    .staged
                    .iter()
                    .chain(&status.unstaged)
                    .map(|entry| entry.path.clone())
                    .collect::<std::collections::HashSet<_>>()
                    .len()
            })
            .unwrap_or(0),
        None => place
            .task
            .as_deref()
            .and_then(|task| machine(place).ok()?.remote_changes(task).ok())
            .map_or(0, |changes| changes.changes.len()),
    }
}

pub fn commit_file(
    place: &TaskPlace,
    sha: &str,
    path: &str,
    old_path: Option<&str>,
) -> Result<CommitFileTexts, String> {
    match place.local_root() {
        Some(root) => dcc_infra::git_history::read_commit_file(root, sha, path, old_path),
        None => machine(place)?
            .git_commit_file(&place.root, sha, path, old_path)
            .map_err(said),
    }
}

pub fn blame(
    place: &TaskPlace,
    path: &str,
    contents: Option<&str>,
    revision: Option<&str>,
) -> Result<Blame, String> {
    match place.local_root() {
        Some(root) => dcc_infra::git_history::read_blame(root, path, contents, revision),
        None => machine(place)?
            .git_blame(&place.root, path, contents, revision)
            .map_err(said),
    }
}

#[derive(Deserialize)]
struct PlaceAnswer {
    head: Option<String>,
    branch: Option<String>,
    #[serde(default)]
    worktrees: Vec<WorktreeAnswer>,
    ahead: Option<usize>,
}

#[derive(Deserialize)]
struct WorktreeAnswer {
    branch: String,
    path: String,
}

impl DesktopApi {
    /// `POST /api/v1/git/history/place` of the server this API is of.
    fn git_history_place(&self, root: &str, base: Option<&str>) -> Result<HistoryPlace, ApiError> {
        let answer: PlaceAnswer = serde_json::from_value(self.post(
            "/api/v1/git/history/place",
            &json!({ "workspaceRoot": root, "base": base }),
        )?)
        .map_err(|error| ApiError::Failed(error.to_string()))?;
        Ok(HistoryPlace {
            head: answer.head,
            branch: answer.branch,
            worktrees: answer
                .worktrees
                .into_iter()
                .map(|tree| (tree.branch, tree.path))
                .collect(),
            ahead: answer.ahead,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_of_this_mac_reads_its_own_disk() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().to_string_lossy().to_string();
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap()
        };
        git(&["init", "-b", "main"]);
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "--allow-empty",
            "-m",
            "first",
        ]);
        let place = TaskPlace::of(&root, None).unwrap();
        let page = log(&place, &LogQuery::default()).unwrap();
        assert_eq!(page.commits[0].subject, "first");
        assert!(head(&place).is_some());
    }

    #[test]
    fn a_task_of_a_machine_never_reads_this_mac_s_disk() {
        // Same folder name here and there: the machine's must not be read here.
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().to_string_lossy().to_string();
        std::process::Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(&root)
            .output()
            .unwrap();
        let place = TaskPlace::of(&format!("dcc-machine://m-1{root}"), None).unwrap();
        assert_eq!(place.root, root);
        // No server answers in tests: the read fails instead of using the disk.
        assert!(log(&place, &LogQuery::default()).is_err());
        assert_eq!(history_place(&place, Some("main")), HistoryPlace::default());
    }
}
