//! The hub's "Issues" (A2): the open issues of the person's GitHub projects,
//! one issue's detail, the task started from one, and what that task's
//! branch and pull request get from it.

use dcc_core::domain::issue_task::{self, IssueDetail, IssueLink};
use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};
use dcc_core::ports::{RepositoryRepo, WorkspaceRepo};
use dcc_infra::db::{SqliteSessionRepo, SqliteWorkspaceRepo, TaskIssue};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use crate::commands::forge::context as forge_context;
use crate::commands::forge::github_issues;
use crate::commands::forge_commands::{ForgeCliProvider, PullRequestHubWarning};
use crate::state::WorkspaceCommandState;

/// How many repositories ask GitHub at once, as the pull request list.
const PARALLELISM: usize = 6;

/// One open issue as the hub's list shows it.
#[derive(Clone, Debug, Serialize, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IssueHubItem {
    pub url: String,
    pub number: u32,
    pub title: String,
    /// `owner/name`
    pub repository: String,
    pub repository_name: String,
    pub repository_root: String,
    pub project_id: String,
    /// Where a task started from it branches off.
    pub base_branch: String,
    pub forge_login: Option<String>,
    pub author: Option<String>,
    pub labels: Vec<String>,
    pub updated_at: Option<String>,
    pub assigned_to_me: bool,
    pub opened_by_me: bool,
    /// The newest task started from it that is not archived.
    pub task_workspace_id: Option<String>,
    pub task_name: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct IssueHubListOutput {
    pub items: Vec<IssueHubItem>,
    pub warnings: Vec<PullRequestHubWarning>,
}

/// Every registered GitHub project's open issues, newest activity first.
/// A project that fails is a warning; the others still come.
pub async fn issue_hub_list_with_state(
    state: &WorkspaceCommandState,
) -> Result<IssueHubListOutput, String> {
    use futures::StreamExt;

    let repo = SqliteWorkspaceRepo::open(&state.db_path).map_err(|error| error.to_string())?;
    let repositories = repo
        .list_repositories()
        .await
        .map_err(|error| error.to_string())?;
    let workspaces = repo
        .list_workspaces()
        .await
        .map_err(|error| error.to_string())?;
    let linked = SqliteSessionRepo::open(&state.db_path)
        .and_then(|sessions| sessions.task_issues())
        .unwrap_or_default();
    let tasks = std::sync::Arc::new(open_tasks(&linked, &workspaces));
    let agent_homes = state.db_path.parent().map(|dir| dir.join("agent-homes"));
    let lookups = repositories
        .into_iter()
        .filter(|repository| !repository.root_path.trim().is_empty())
        .filter(|repository| {
            agent_homes.as_ref().is_none_or(|homes| {
                !std::path::Path::new(repository.root_path.trim()).starts_with(homes)
            })
        })
        .map(|repository| {
            let db_path = state.db_path.clone();
            let tasks = std::sync::Arc::clone(&tasks);
            async move {
                let looked_up = repository.clone();
                let result = tokio::task::spawn_blocking(move || {
                    items_for_repository(&db_path, &looked_up, &tasks)
                })
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
                (repository, result)
            }
        });
    let results: Vec<_> = futures::stream::iter(lookups)
        .buffered(PARALLELISM)
        .collect()
        .await;
    let mut output = IssueHubListOutput::default();
    for (repository, result) in results {
        match result {
            Ok(Some(mut items)) => output.items.append(&mut items),
            // GitLab and remotes without a forge: not in this list yet.
            Ok(None) => {}
            Err(message) => output.warnings.push(PullRequestHubWarning {
                repository_name: repository.name.clone(),
                repository_root: repository.root_path.clone(),
                message,
            }),
        }
    }
    output
        .items
        .sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
    Ok(output)
}

/// Each issue's newest task, by URL, leaving archived tasks out.
fn open_tasks(linked: &[TaskIssue], workspaces: &[Workspace]) -> Vec<(String, String, String)> {
    linked
        .iter()
        .filter_map(|task| {
            let workspace = workspaces.iter().find(|workspace| {
                workspace.id.0 == task.workspace_id && workspace.state != WorkspaceState::Archived
            })?;
            Some((
                task.link.url.clone(),
                workspace.id.0.clone(),
                workspace
                    .name
                    .clone()
                    .unwrap_or_else(|| task.link.title.clone()),
            ))
        })
        .collect()
}

fn items_for_repository(
    db_path: &std::path::Path,
    repository: &dcc_core::domain::repository::Repository,
    tasks: &[(String, String, String)],
) -> Result<Option<Vec<IssueHubItem>>, String> {
    let root = repository.root_path.trim();
    let Some(context) = forge_context::resolve_workspace_forge_context(
        db_path,
        root,
        repository.forge_login.as_deref(),
    )?
    else {
        return Ok(None);
    };
    if context.provider != ForgeCliProvider::Github {
        return Ok(None);
    }
    let login = context.effective_login.as_deref();
    let raw = github_issues::list_issues_json(root, &context.host, login)?;
    let me = context.effective_login.clone().or(context.login.clone());
    let slug = format!("{}/{}", context.namespace, context.repo);
    Ok(Some(
        raw.as_array()
            .ok_or_else(|| "GitHub returned an unexpected issue list.".to_string())?
            .iter()
            .filter_map(|value| item(value, repository, &slug, me.as_deref(), tasks))
            .collect(),
    ))
}

fn item(
    value: &Value,
    repository: &dcc_core::domain::repository::Repository,
    slug: &str,
    me: Option<&str>,
    tasks: &[(String, String, String)],
) -> Option<IssueHubItem> {
    let url = value.get("url")?.as_str()?.to_string();
    let author = value
        .pointer("/author/login")
        .and_then(Value::as_str)
        .map(str::to_string);
    let is_me = |login: &str| me.is_some_and(|me| me.eq_ignore_ascii_case(login));
    let task = tasks.iter().find(|(task_url, ..)| *task_url == url);
    Some(IssueHubItem {
        number: value.get("number")?.as_u64()? as u32,
        title: value
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        repository: slug.to_string(),
        repository_name: repository.name.clone(),
        repository_root: repository.root_path.clone(),
        project_id: repository.project_id.0.clone(),
        base_branch: repository.base_branch.clone(),
        forge_login: repository.forge_login.clone(),
        labels: github_issues::label_names(value),
        updated_at: value
            .get("updatedAt")
            .and_then(Value::as_str)
            .map(str::to_string),
        assigned_to_me: github_issues::assignee_logins(value)
            .iter()
            .any(|login| is_me(login)),
        opened_by_me: author.as_deref().is_some_and(is_me),
        author,
        task_workspace_id: task.map(|(_, id, _)| id.clone()),
        task_name: task.map(|(.., name)| name.clone()),
        url,
    })
}

#[derive(Clone, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct IssueHubDetailInput {
    pub repository_root: String,
    pub number: u32,
    #[serde(default)]
    pub forge_login: Option<String>,
}

/// One issue's detail, read when it is picked; the tasks tied to it take
/// its title and state as they are now.
pub async fn issue_hub_detail_with_state(
    state: &WorkspaceCommandState,
    input: IssueHubDetailInput,
) -> Result<IssueDetail, String> {
    let db_path = state.db_path.clone();
    let detail = tokio::task::spawn_blocking(move || {
        let root = input.repository_root.trim();
        let context = forge_context::resolve_workspace_forge_context(
            &db_path,
            root,
            input.forge_login.as_deref(),
        )?
        .filter(|context| context.provider == ForgeCliProvider::Github)
        .ok_or_else(|| "This project has no GitHub remote.".to_string())?;
        let raw = github_issues::issue_view_json(
            root,
            &context.host,
            context.effective_login.as_deref(),
            input.number,
        )?;
        let slug = format!("{}/{}", context.namespace, context.repo);
        github_issues::issue_detail(&raw, &slug)
            .ok_or_else(|| "GitHub returned an unexpected issue.".to_string())
    })
    .await
    .map_err(|error| error.to_string())??;
    if let Ok(sessions) = SqliteSessionRepo::open(&state.db_path) {
        let _ = sessions.update_task_issue(&detail.url, &detail.title, &detail.state);
    }
    Ok(detail)
}

/// Ties a task just created from the issue to it, with the text its first
/// message carries for the agent.
pub fn link_task_issue_with_state(
    state: &WorkspaceCommandState,
    workspace_id: &str,
    detail: &IssueDetail,
) -> Result<(), String> {
    let sessions = SqliteSessionRepo::open(&state.db_path).map_err(|error| error.to_string())?;
    let link = IssueLink {
        url: detail.url.clone(),
        number: detail.number,
        repository: detail.repository.clone(),
        title: detail.title.clone(),
        state: detail.state.clone(),
    };
    sessions
        .link_task_issue(
            &WorkspaceId(workspace_id.to_string()),
            &link,
            &issue_task::context(detail),
        )
        .map_err(|error| error.to_string())
}

/// The task's issue, if it came from one.
pub fn task_issue(db_path: &std::path::Path, workspace_id: &str) -> Option<TaskIssue> {
    SqliteSessionRepo::open(db_path)
        .ok()?
        .task_issue(workspace_id)
        .ok()
        .flatten()
}

/// `issue-142-frete-gratis` for a task started from issue #142.
pub fn issue_branch(db_path: &std::path::Path, workspace_id: &str) -> Option<String> {
    task_issue(db_path, workspace_id)
        .map(|task| issue_task::branch_name(task.link.number, &task.link.title))
}

/// The task at `root`, by its id: the delivery paths only know the root.
pub async fn workspace_id_at(db_path: &std::path::Path, root: &str) -> Option<String> {
    let repo = SqliteWorkspaceRepo::open(db_path).ok()?;
    dcc_infra::workspace_git::find_workspace_by_root(&repo, root)
        .await
        .ok()
        .flatten()
        .map(|workspace| workspace.id.0)
}

/// The branch a task's first push creates: its issue's, else from its title.
pub async fn preferred_branch_at(
    db_path: &std::path::Path,
    root: &str,
    title: Option<&str>,
) -> Option<String> {
    let issue = match workspace_id_at(db_path, root).await {
        Some(id) => issue_branch(db_path, &id),
        None => None,
    };
    issue.or_else(|| super::workspace_support::preferred_workspace_branch_name(title))
}

/// The pull request's description for a task started from an issue: what
/// the person wrote, else what `gh --fill` would write from the commits,
/// ending with "Closes #N". `None` keeps `gh`'s own fill (no issue).
pub fn issue_pull_request_body(
    db_path: &std::path::Path,
    workspace_id: &str,
    root: &str,
    base_branch: &str,
    body: Option<&str>,
) -> Option<String> {
    let issue = task_issue(db_path, workspace_id)?;
    let number = issue.link.number;
    let written = body.map(str::trim).unwrap_or_default();
    let only_closes = written.is_empty()
        || written.eq_ignore_ascii_case(&issue_task::closes_line(number));
    let text = if only_closes {
        commits_body(root, base_branch)
    } else {
        written.to_string()
    };
    Some(issue_task::with_closes(&text, number))
}

/// `gh pr create --fill`'s body: one commit's body, else the subjects.
fn commits_body(root: &str, base_branch: &str) -> String {
    let range = format!("{base_branch}..HEAD");
    let Ok(output) = std::process::Command::new("git")
        .current_dir(root)
        .args(["log", "--reverse", "--format=%s%x1f%b%x1e", &range])
        .output()
    else {
        return String::new();
    };
    if !output.status.success() {
        return String::new();
    }
    fill_body(&String::from_utf8_lossy(&output.stdout))
}

fn fill_body(log: &str) -> String {
    let commits: Vec<(&str, &str)> = log
        .split('\u{1e}')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| entry.split_once('\u{1f}'))
        .collect();
    match commits.as_slice() {
        [] => String::new(),
        [(_, body)] => body.trim().to_string(),
        many => many
            .iter()
            .map(|(subject, _)| format!("- {}", subject.trim()))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fill_is_one_commits_body_or_the_subjects() {
        assert_eq!(fill_body("fix: frete\u{1f}Calcula depois do cupom.\n\u{1e}\n"), "Calcula depois do cupom.");
        assert_eq!(
            fill_body("fix: frete\u{1f}\u{1e}\ntest: cupom\u{1f}corpo\u{1e}\n"),
            "- fix: frete\n- test: cupom"
        );
        assert_eq!(fill_body(""), "");
    }
}
