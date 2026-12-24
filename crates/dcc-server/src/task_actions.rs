//! The task list's own changes to a task: rename, pin, put on hold, wake,
//! complete, restore. One way wherever the task lives: this app runs them
//! on its own database, and asks a machine that owns the task to run the
//! same (`POST /api/v1/workspaces/:id/action`), through the same
//! `dcc_infra::workspace_actions` the desktop's commands call.

use std::path::Path;

use chrono::Utc;
use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::domain::workspace_bundle::{WorkspaceBundleId, WorkspaceBundleState};
use dcc_core::ports::WorkspaceBundleRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::workspace_actions as actions;
use futures::executor::block_on;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum TaskAction {
    Rename(String),
    SetPinned(bool),
    /// An RFC 3339 instant, or `None` to wake the task.
    Snooze(Option<String>),
    /// "Em espera".
    Archive,
    Complete,
    Restore,
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// Runs `action` on a task; a multi-project task changes state as a whole.
/// Answers the tasks a completion covers, whose conversations then go to
/// the memory; none for any other change.
pub fn run(
    db_path: &Path,
    task_id: &str,
    bundle_id: Option<&str>,
    action: &TaskAction,
) -> Result<Vec<WorkspaceId>, String> {
    let repo = SqliteWorkspaceRepo::open(db_path).map_err(text)?;
    let bundle_state = match action {
        TaskAction::Archive => Some(WorkspaceBundleState::Archived),
        TaskAction::Complete => Some(WorkspaceBundleState::Completed),
        TaskAction::Restore => Some(WorkspaceBundleState::Ready),
        _ => None,
    };
    if let (Some(bundle_id), Some(state)) = (bundle_id, bundle_state) {
        let bundle_id = WorkspaceBundleId(bundle_id.to_string());
        let summary =
            block_on(repo.set_workspace_bundle_state(&bundle_id, state, Utc::now().to_rfc3339()))
                .map_err(text)?
                .ok_or_else(|| format!("workspace bundle not found: {}", bundle_id.0))?;
        return Ok(if *action == TaskAction::Complete {
            summary
                .members
                .into_iter()
                .map(|member| member.workspace_id)
                .collect()
        } else {
            Vec::new()
        });
    }
    let target = task_id.to_string();
    block_on(async {
        match action {
            TaskAction::Rename(name) => actions::rename_workspace(&repo, target, name)
                .await
                .map(drop),
            TaskAction::SetPinned(pinned) => actions::set_workspace_pinned(&repo, target, *pinned)
                .await
                .map(drop),
            TaskAction::Snooze(until) => {
                actions::set_workspace_snooze(&repo, target, until.as_deref())
                    .await
                    .map(drop)
            }
            TaskAction::Archive => actions::archive_workspace(&repo, target).await.map(drop),
            TaskAction::Complete => actions::complete_workspace(&repo, target).await.map(drop),
            TaskAction::Restore => actions::restore_workspace(&repo, target).await.map(drop),
        }
    })?;
    Ok(if *action == TaskAction::Complete {
        vec![WorkspaceId(task_id.to_string())]
    } else {
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::project::ProjectId;
    use dcc_core::domain::workspace::{Workspace, WorkspaceState};
    use dcc_core::domain::workspace_bundle::{
        WorkspaceBundle, WorkspaceBundleIsolation, WorkspaceBundleMember,
    };
    use dcc_core::ports::WorkspaceRepo;

    fn tasks(dir: &Path, ids: &[&str]) -> std::path::PathBuf {
        let path = dir.join("dcc.sqlite");
        let repo = SqliteWorkspaceRepo::open(&path).unwrap();
        for id in ids {
            block_on(repo.save_workspace(&Workspace {
                id: WorkspaceId(id.to_string()),
                project_id: ProjectId("p-1".into()),
                name: Some(id.to_string()),
                root_path: dir.display().to_string(),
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
            }))
            .unwrap();
        }
        path
    }

    #[test]
    fn completing_a_task_hands_its_conversations_to_the_memory() {
        let dir = tempfile::tempdir().unwrap();
        let db = tasks(dir.path(), &["w-1"]);
        let renamed = run(&db, "w-1", None, &TaskAction::Rename("Outra".into())).unwrap();
        assert!(renamed.is_empty());
        let completed = run(&db, "w-1", None, &TaskAction::Complete).unwrap();
        assert_eq!(completed, vec![WorkspaceId("w-1".into())]);
    }

    #[test]
    fn a_multi_project_task_completes_every_member() {
        let dir = tempfile::tempdir().unwrap();
        let db = tasks(dir.path(), &["w-1", "w-2"]);
        let repo = SqliteWorkspaceRepo::open(&db).unwrap();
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
                state: WorkspaceBundleState::Ready,
                isolation: WorkspaceBundleIsolation::Local,
                created_at: "2026-12-01T00:00:00Z".into(),
                updated_at: "2026-12-01T00:00:00Z".into(),
            },
            &[member("w-1", 0), member("w-2", 1)],
        ))
        .unwrap();

        let completed = run(&db, "w-1", Some("b-1"), &TaskAction::Complete).unwrap();
        assert_eq!(
            completed,
            vec![WorkspaceId("w-1".into()), WorkspaceId("w-2".into())]
        );
        assert!(run(&db, "w-1", Some("gone"), &TaskAction::Complete).is_err());

        // Brought back, every member keeps when.
        run(&db, "w-1", Some("b-1"), &TaskAction::Restore).unwrap();
        for id in ["w-1", "w-2"] {
            assert!(reopened(&repo, id).is_some(), "{id}");
        }
    }

    fn reopened(repo: &SqliteWorkspaceRepo, id: &str) -> Option<String> {
        let task = block_on(repo.get_workspace(&WorkspaceId(id.into())))
            .unwrap()
            .unwrap();
        assert_eq!(task.state, WorkspaceState::Ready);
        task.reopened_at
    }

    #[test]
    fn a_task_brought_back_keeps_when() {
        let dir = tempfile::tempdir().unwrap();
        let db = tasks(dir.path(), &["w-1"]);
        let repo = SqliteWorkspaceRepo::open(&db).unwrap();
        assert_eq!(reopened(&repo, "w-1"), None);
        run(&db, "w-1", None, &TaskAction::Complete).unwrap();
        run(&db, "w-1", None, &TaskAction::Restore).unwrap();
        assert!(reopened(&repo, "w-1").is_some());
    }

    #[test]
    fn an_action_travels_as_the_machine_reads_it() {
        let action = TaskAction::Snooze(Some("2026-12-18T09:00:00Z".into()));
        let sent = serde_json::to_value(&action).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({ "kind": "snooze", "value": "2026-12-18T09:00:00Z" })
        );
        assert_eq!(serde_json::from_value::<TaskAction>(sent).unwrap(), action);
        assert_eq!(
            serde_json::to_value(TaskAction::Complete).unwrap(),
            serde_json::json!({ "kind": "complete" })
        );
    }
}
