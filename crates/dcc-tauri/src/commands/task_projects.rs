//! The projects of a multi-project task as its delivery sees them. Each is
//! a workspace of its own, committed, sent and merged on its own; the
//! conversation and the state belong to the task.
use chrono::Utc;
use dcc_core::{
    domain::{
        workspace::WorkspaceId,
        workspace_bundle::{WorkspaceBundleState, WorkspaceBundleSummary},
    },
    ports::{RepositoryRepo, WorkspaceBundleRepo, WorkspaceRepo},
};
use dcc_infra::db::SqliteWorkspaceRepo;
use serde::Serialize;

/// One project of a multi-project task, in the task's order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProject {
    pub workspace_id: String,
    pub project_id: String,
    pub name: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub root_path: String,
}

async fn task_of(
    repo: &SqliteWorkspaceRepo,
    workspace_id: &WorkspaceId,
) -> Result<Option<WorkspaceBundleSummary>, String> {
    repo.get_workspace_bundle_for_workspace(workspace_id)
        .await
        .map_err(|error| error.to_string())
}

fn folder_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_string()
}

/// The projects of the task `workspace_id` belongs to; none for a task of
/// one project.
pub async fn projects(
    repo: &SqliteWorkspaceRepo,
    workspace_id: &str,
) -> Result<Vec<TaskProject>, String> {
    let Some(task) = task_of(repo, &WorkspaceId(workspace_id.to_string())).await? else {
        return Ok(Vec::new());
    };
    let known = repo
        .list_repositories()
        .await
        .map_err(|error| error.to_string())?;
    let mut projects = Vec::with_capacity(task.members.len());
    for member in task.members {
        let Some(workspace) = repo
            .get_workspace(&member.workspace_id)
            .await
            .map_err(|error| error.to_string())?
        else {
            continue;
        };
        let repository = known
            .iter()
            .find(|repository| repository.root_path == workspace.root_path);
        let name = repository
            .map(|repository| {
                repository
                    .display_name
                    .clone()
                    .unwrap_or_else(|| repository.name.clone())
            })
            .unwrap_or_else(|| folder_name(&workspace.root_path));
        projects.push(TaskProject {
            workspace_id: workspace.id.0,
            project_id: workspace.project_id.0,
            name,
            icon: repository.and_then(|repository| repository.icon.clone()),
            color: repository.and_then(|repository| repository.color.clone()),
            root_path: workspace.root_path,
        });
    }
    Ok(projects)
}

/// Where the task's conversation is: its first project, or the workspace
/// itself for a task of one project.
pub(crate) async fn conversation_workspace(
    repo: &SqliteWorkspaceRepo,
    workspace_id: &WorkspaceId,
) -> Result<WorkspaceId, String> {
    Ok(task_of(repo, workspace_id).await?.map_or_else(
        || workspace_id.clone(),
        |task| task.bundle.primary_workspace_id,
    ))
}

/// Changes the state of the whole task when `workspace_id` is one of
/// several projects; `None` for a task of one project, which changes on its
/// own. Answers the workspaces it covers.
pub(crate) async fn set_task_state(
    repo: &SqliteWorkspaceRepo,
    workspace_id: &str,
    state: WorkspaceBundleState,
) -> Result<Option<Vec<WorkspaceId>>, String> {
    let Some(task) = task_of(repo, &WorkspaceId(workspace_id.to_string())).await? else {
        return Ok(None);
    };
    let changed = repo
        .set_workspace_bundle_state(&task.bundle.id, state, Utc::now().to_rfc3339())
        .await
        .map_err(|error| error.to_string())?
        .unwrap_or(task);
    Ok(Some(
        changed
            .members
            .into_iter()
            .map(|member| member.workspace_id)
            .collect(),
    ))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use dcc_core::domain::{
        project::ProjectId,
        workspace::{Workspace, WorkspaceState},
        workspace_bundle::{
            WorkspaceBundle, WorkspaceBundleId, WorkspaceBundleIsolation, WorkspaceBundleMember,
        },
    };
    use futures::executor::block_on;

    fn workspace(id: &str, root: &str) -> Workspace {
        Workspace {
            id: WorkspaceId(id.into()),
            project_id: ProjectId(format!("p-{id}")),
            name: None,
            root_path: root.into(),
            base_branch: "main".into(),
            worktree_path: None,
            source: None,
            state: WorkspaceState::Ready,
            setup_report: None,
            pinned_at: None,
            snoozed_until: None,
            reopened_at: None,
            created_at: "2026-12-01T00:00:00Z".into(),
            updated_at: "2026-12-01T00:00:00Z".into(),
        }
    }

    pub(crate) fn repo(dir: &std::path::Path) -> SqliteWorkspaceRepo {
        let repo = SqliteWorkspaceRepo::open(&dir.join("dcc.sqlite")).unwrap();
        for (id, root) in [
            ("api", "/p/loja-api"),
            ("web", "/p/loja-web"),
            ("only", "/p/site"),
        ] {
            block_on(repo.save_workspace(&workspace(id, root))).unwrap();
        }
        let id = WorkspaceBundleId("b".into());
        let members = ["api", "web"].map(|member| WorkspaceBundleMember {
            bundle_id: id.clone(),
            workspace_id: WorkspaceId(member.into()),
            created_for_bundle: true,
            position: u32::from(member == "web"),
        });
        block_on(repo.save_workspace_bundle(
            &WorkspaceBundle {
                id,
                name: "Frete".into(),
                primary_workspace_id: WorkspaceId("api".into()),
                state: WorkspaceBundleState::Ready,
                isolation: WorkspaceBundleIsolation::Worktree,
                created_at: "2026-12-01T00:00:00Z".into(),
                updated_at: "2026-12-01T00:00:00Z".into(),
            },
            &members,
        ))
        .unwrap();
        repo
    }

    #[test]
    fn any_project_names_the_whole_task() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo(dir.path());
        let names = |id: &str| -> Vec<String> {
            block_on(projects(&repo, id))
                .unwrap()
                .into_iter()
                .map(|project| project.name)
                .collect()
        };
        assert_eq!(names("web"), ["loja-api", "loja-web"]);
        assert!(names("only").is_empty());
        let conversation = |id: &str| {
            block_on(conversation_workspace(&repo, &WorkspaceId(id.into())))
                .unwrap()
                .0
        };
        assert_eq!(conversation("web"), "api");
        assert_eq!(conversation("only"), "only");
    }

    #[test]
    fn the_task_completes_with_all_its_projects() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo(dir.path());
        let done = |id: &str| {
            block_on(set_task_state(&repo, id, WorkspaceBundleState::Completed)).unwrap()
        };
        assert_eq!(done("only"), None);
        assert_eq!(done("web").unwrap().len(), 2);
        for id in ["api", "web"] {
            let workspace = block_on(repo.get_workspace(&WorkspaceId(id.into())))
                .unwrap()
                .unwrap();
            assert_eq!(workspace.state, WorkspaceState::Completed);
        }
    }
}
