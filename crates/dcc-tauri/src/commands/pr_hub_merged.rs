//! The person's own pull requests as the reviewed-search answer lists them,
//! open (`mine`) and merged last (`merged`), each with its task: how a
//! computer without a window learns that a task's pull request merged,
//! with no `gh` of its own. An open one is what ties a pull request to its
//! task before the task is completed and its branch is gone.

use std::cell::RefCell;
use std::collections::HashMap;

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
/// merged one only by what DCC saved for the task, as another task may be
/// on that branch's name by then. Each checkout's git is read once at most.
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
        .map(|task| task.workspace_id);
    }
}

#[cfg(test)]
mod tests {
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
}
