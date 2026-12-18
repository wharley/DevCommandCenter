//! The hub's "Issues" (A2): the open issues of the person's GitHub projects
//! (one read when the tab opens), one issue's detail, the task started from
//! it, and the task's issue as the sidebar, the header and the composer
//! show it (read from the database, as the rest of the task).

use std::path::Path;

use dcc_core::domain::issue_task::IssueDetail;
use dcc_infra::db::SqliteSessionRepo;
use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, CreateTaskRequest, CreatedTask, DesktopApi};
use super::pr_hub::Warning;

/// The list asks every project's GitHub: past the usual 20s.
const FORGE_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IssueItem {
    pub url: String,
    pub number: u32,
    pub title: String,
    /// `owner/name`
    pub repository: String,
    pub repository_name: String,
    pub repository_root: String,
    pub project_id: String,
    pub base_branch: String,
    pub forge_login: Option<String>,
    pub author: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    pub updated_at: Option<String>,
    pub assigned_to_me: bool,
    pub opened_by_me: bool,
    pub task_workspace_id: Option<String>,
    pub task_name: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueList {
    pub items: Vec<IssueItem>,
    #[serde(default)]
    pub warnings: Vec<Warning>,
}

/// The tabs over the list: assigned to the person, opened by them, every
/// open one of their projects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IssueFilter {
    #[default]
    ForMe,
    Mine,
    All,
}

impl IssueFilter {
    pub const ALL: [IssueFilter; 3] = [IssueFilter::ForMe, IssueFilter::Mine, IssueFilter::All];

    pub fn key(self) -> &'static str {
        match self {
            IssueFilter::ForMe => "forMe",
            IssueFilter::Mine => "mine",
            IssueFilter::All => "all",
        }
    }

    pub fn holds(self, item: &IssueItem) -> bool {
        match self {
            IssueFilter::ForMe => item.assigned_to_me,
            IssueFilter::Mine => item.opened_by_me,
            IssueFilter::All => true,
        }
    }
}

/// The filter's issues whose title, number or repository has `query`.
pub fn filtered(items: &[IssueItem], filter: IssueFilter, query: &str) -> Vec<IssueItem> {
    let query = query.trim().to_lowercase();
    let number = query.trim_start_matches('#');
    items
        .iter()
        .filter(|item| filter.holds(item))
        .filter(|item| {
            query.is_empty()
                || item.title.to_lowercase().contains(&query)
                || item.repository.to_lowercase().contains(&query)
                || item.url.to_lowercase() == query
                || item.number.to_string() == number
        })
        .cloned()
        .collect()
}

/// Nothing came and every project failed for the GitHub CLI's login: the
/// hub asks for `gh auth login` instead of listing the failures.
pub fn logged_out(list: &IssueList) -> bool {
    list.items.is_empty()
        && !list.warnings.is_empty()
        && list.warnings.iter().all(|warning| {
            let message = warning.message.to_lowercase();
            message.contains("auth login")
                || message.contains("not logged in")
                || message.contains("gh_token")
                || message.contains("authentication")
        })
}

/// An issue the person is assigned to in a repository that is not one of
/// their projects (the check-in's search): listed apart, no task from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Elsewhere {
    pub url: String,
    pub number: u32,
    pub repository: String,
    pub title: String,
    pub updated_at: String,
}

/// The assigned issues the projects' lists do not have.
pub fn elsewhere(asked: &[super::pr_hub::Asked], listed: &[IssueItem]) -> Vec<Elsewhere> {
    asked
        .iter()
        .filter(|issue| issue.project_id.is_none())
        .filter(|issue| !listed.iter().any(|item| item.url == issue.url))
        .map(|issue| Elsewhere {
            url: issue.url.clone(),
            number: issue.number,
            repository: issue.repository.clone(),
            title: issue.title.clone(),
            updated_at: issue.updated_at.clone(),
        })
        .collect()
}

/// A task's issue, as the sidebar row, the header chip and the composer use
/// it; `context` is what the first message carries for the agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskIssue {
    pub url: String,
    pub number: u32,
    pub repository: String,
    pub title: String,
    pub open: bool,
    pub context: String,
}

impl From<dcc_infra::db::TaskIssue> for TaskIssue {
    fn from(task: dcc_infra::db::TaskIssue) -> Self {
        Self {
            open: task.link.state != "closed",
            url: task.link.url,
            number: task.link.number,
            repository: task.link.repository,
            title: task.link.title,
            context: task.context,
        }
    }
}

/// The task's issue, when it came from one: a machine's task, as its
/// machine last listed it.
pub fn task_issue(db_path: &Path, workspace_id: &str) -> Option<TaskIssue> {
    if let Some(machine) = super::task_place::TaskPlace::machine_of_task(workspace_id) {
        return super::machine_lists::current()
            .into_iter()
            .find(|tasks| tasks.machine == machine)?
            .list
            .issues
            .into_iter()
            .find(|issue| issue.workspace_id == workspace_id)
            .map(TaskIssue::from);
    }
    SqliteSessionRepo::open_read_only(db_path)
        .ok()?
        .task_issue(workspace_id)
        .ok()
        .flatten()
        .map(TaskIssue::from)
}

fn decode<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    /// The open issues of every GitHub project.
    pub fn issue_hub_list(&self) -> Result<IssueList, ApiError> {
        decode(self.request_waiting(
            "POST",
            "/api/v1/issue-hub/list",
            Some(&json!({})),
            FORGE_WAIT,
        )?)
    }

    /// One issue's description, labels and last comments.
    pub fn issue_hub_detail(&self, item: &IssueItem) -> Result<IssueDetail, ApiError> {
        decode(self.request_waiting(
            "POST",
            "/api/v1/issue-hub/detail",
            Some(&json!({
                "repositoryRoot": item.repository_root,
                "number": item.number,
                "forgeLogin": item.forge_login,
            })),
            FORGE_WAIT,
        )?)
    }

    /// "Começar tarefa": a task in the issue's project, in a protected
    /// worktree, named after it and tied to it.
    pub fn start_issue_task(
        &self,
        item: &IssueItem,
        detail: &IssueDetail,
    ) -> Result<CreatedTask, ApiError> {
        let created = self.create_task(&CreateTaskRequest {
            project_id: item.project_id.clone(),
            workspace_root: item.repository_root.clone(),
            base_branch: item.base_branch.clone(),
            worktree: true,
            include_linked_folders: true,
            bundle_name: String::new(),
            name: Some(detail.title.clone()),
        })?;
        self.post(
            "/api/v1/issue-hub/link",
            &json!({ "workspaceId": created.workspace_id, "issue": detail }),
        )?;
        Ok(created)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(number: u32, title: &str, mine: bool, assigned: bool) -> IssueItem {
        IssueItem {
            url: format!("https://github.com/acme/loja/issues/{number}"),
            number,
            title: title.into(),
            repository: "acme/loja".into(),
            repository_name: "loja".into(),
            repository_root: "/loja".into(),
            project_id: "p".into(),
            base_branch: "main".into(),
            forge_login: None,
            author: None,
            labels: Vec::new(),
            updated_at: None,
            assigned_to_me: assigned,
            opened_by_me: mine,
            task_workspace_id: None,
            task_name: None,
        }
    }

    #[test]
    fn each_filter_holds_its_issues_and_the_search_finds_by_number() {
        let items = [
            item(142, "Frete grátis", false, true),
            item(138, "Exportar CSV", true, false),
        ];
        assert_eq!(filtered(&items, IssueFilter::ForMe, "").len(), 1);
        assert_eq!(filtered(&items, IssueFilter::Mine, "")[0].number, 138);
        assert_eq!(filtered(&items, IssueFilter::All, "#142")[0].number, 142);
        assert_eq!(filtered(&items, IssueFilter::All, "frete")[0].number, 142);
        assert!(filtered(&items, IssueFilter::All, "nada").is_empty());
    }

    #[test]
    fn issues_elsewhere_are_the_assigned_ones_no_project_lists() {
        let asked = |url: &str, project: Option<&str>| super::super::pr_hub::Asked {
            url: url.into(),
            number: 1,
            repository: "x/y".into(),
            title: "t".into(),
            author: None,
            updated_at: String::new(),
            project_id: project.map(str::to_string),
        };
        let listed = [item(142, "Frete", false, true)];
        let found = elsewhere(
            &[
                asked("https://github.com/x/y/issues/1", None),
                asked("https://github.com/x/y/issues/2", Some("p")),
                asked(&listed[0].url, None),
            ],
            &listed,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "https://github.com/x/y/issues/1");
    }
}
