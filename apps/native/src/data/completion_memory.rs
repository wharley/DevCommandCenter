//! Completing a task sends its conversations to ai-memory, in the background
//! and on the backend this process hosts, as the API's completion does
//! (`complete_workspace_with_state`). A failure stays in the outbox and the
//! periodic drain retries it; deleting the task later still requires it.

use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::domain::workspace_bundle::WorkspaceBundleId;
use dcc_core::ports::WorkspaceBundleRepo;
use dcc_infra::db::SqliteWorkspaceRepo;

use crate::data::host;

/// Never blocks the completion: without a hosted backend nothing runs here,
/// and the deletion checkpoint exports what is still missing.
pub fn export_after_completion(
    repo: SqliteWorkspaceRepo,
    task_id: String,
    bundle_id: Option<String>,
) {
    let Some(hosted) = host::current() else {
        return;
    };
    let workspace = hosted.workspace.clone();
    host::spawn(async move {
        let ids = match task_workspaces(&repo, task_id, bundle_id).await {
            Ok(ids) => ids,
            Err(error) => {
                eprintln!("[dcc-native] completion memory checkpoint skipped: {error}");
                return;
            }
        };
        if let Err(error) = workspace
            .checkpoint_ai_memory_for_workspaces(&ids, false)
            .await
        {
            eprintln!("[dcc-native] completion memory checkpoint failed: {error}");
        }
    });
}

/// The tasks whose sessions the completion covers: a multi-project task
/// completes all its members at once.
async fn task_workspaces(
    repo: &SqliteWorkspaceRepo,
    task_id: String,
    bundle_id: Option<String>,
) -> Result<Vec<WorkspaceId>, String> {
    let Some(bundle_id) = bundle_id else {
        return Ok(vec![WorkspaceId(task_id)]);
    };
    let summary = repo
        .get_workspace_bundle(&WorkspaceBundleId(bundle_id.clone()))
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("workspace bundle not found: {bundle_id}"))?;
    Ok(summary
        .members
        .into_iter()
        .map(|member| member.workspace_id)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::workspace_bundle::{
        WorkspaceBundle, WorkspaceBundleIsolation, WorkspaceBundleMember, WorkspaceBundleState,
    };
    use futures::executor::block_on;

    #[test]
    fn a_single_task_checkpoints_itself() {
        let dir = tempfile::tempdir().unwrap();
        let repo = SqliteWorkspaceRepo::open(&dir.path().join("dcc.sqlite")).unwrap();
        let ids = block_on(task_workspaces(&repo, "w-1".into(), None)).unwrap();
        assert_eq!(ids, vec![WorkspaceId("w-1".into())]);
    }

    #[test]
    fn a_multi_project_task_checkpoints_every_member() {
        let dir = tempfile::tempdir().unwrap();
        crate::test_support::task_database(dir.path(), "w-1", dir.path(), None);
        let path = crate::test_support::task_database(dir.path(), "w-2", dir.path(), None);
        let repo = SqliteWorkspaceRepo::open(&path).unwrap();
        let id = WorkspaceBundleId("b-1".into());
        let member = |workspace: &str, position| WorkspaceBundleMember {
            bundle_id: id.clone(),
            workspace_id: WorkspaceId(workspace.into()),
            created_for_bundle: position == 0,
            position,
        };
        block_on(repo.save_workspace_bundle(
            &WorkspaceBundle {
                id: id.clone(),
                name: "Duas frentes".into(),
                primary_workspace_id: WorkspaceId("w-1".into()),
                state: WorkspaceBundleState::Completed,
                isolation: WorkspaceBundleIsolation::Local,
                created_at: "2026-12-01T00:00:00Z".into(),
                updated_at: "2026-12-01T00:00:00Z".into(),
            },
            &[member("w-1", 0), member("w-2", 1)],
        ))
        .unwrap();

        let ids = block_on(task_workspaces(&repo, "w-1".into(), Some("b-1".into()))).unwrap();
        assert_eq!(
            ids,
            vec![WorkspaceId("w-1".into()), WorkspaceId("w-2".into())]
        );
        assert!(block_on(task_workspaces(&repo, "w-1".into(), Some("gone".into()))).is_err());
    }
}
