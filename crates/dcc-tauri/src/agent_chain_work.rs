//! The tasks a request already has, read where they live
//! (`dcc_core::domain::agent_chain_work`): at a return, the tasks the pass
//! opened (or continued), with the branch their worktree is on; at a
//! teammate's `dcc_open_task`, what its turn carries; and at a task's
//! start, the task to continue when it still exists.

use std::path::Path;

use dcc_core::domain::agent_chain_work::{prior_work, PriorWork};
use dcc_core::domain::session::{SessionEventKind, SessionId, SessionProjection};
use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};
use dcc_core::ports::{DelegationRepo, SessionEventRepo, WorkspaceRepo};
use dcc_infra::db::SqliteWorkspaceRepo;

use crate::state::SessionCommandState;

/// The tasks the turn that `pass` started in `session_id` opened, after the
/// ones `pass` itself carried (a chain of three keeps the first). Each once.
pub async fn work_of_pass(
    state: &SessionCommandState,
    session_id: &SessionId,
    pass: &str,
    by: &str,
) -> Result<Vec<PriorWork>, String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    let events = SessionEventRepo::list_events_by_session(state, session_id)
        .await
        .map_err(text)?;
    let turn = events.iter().rev().find_map(|event| match &event.kind {
        SessionEventKind::TurnStarted {
            turn_id, prompt, ..
        } if prompt == pass => Some(turn_id.clone()),
        _ => None,
    });
    let mut work = prior_work(pass);
    let Some(turn) = turn else {
        return Ok(work);
    };
    let tasks = DelegationRepo::list_delegations(state, None, Some(session_id))
        .await
        .map_err(text)?;
    for task in tasks {
        if task.parent_turn_id.as_ref() != Some(&turn) {
            continue;
        }
        let Some(target) = task.budget.new_task.as_ref() else {
            continue;
        };
        let Some(task_id) = target.workspace_id.clone() else {
            continue;
        };
        if work.iter().any(|known| known.task_id == task_id) {
            continue;
        }
        let Some(workspace) = live_task(state, &task_id).await else {
            continue;
        };
        work.push(PriorWork {
            task_id,
            project_id: target.project_id.clone(),
            branch: branch_of(&workspace).await,
            by: by.to_string(),
            folder: folder_of(&workspace),
        });
    }
    Ok(work)
}

/// What the turn running in `session_id` carries: the work its pass came
/// with. Empty outside a pass, or when it carries none.
pub async fn carried_now(
    state: &SessionCommandState,
    session_id: &SessionId,
) -> Result<Vec<PriorWork>, String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    let events = SessionEventRepo::list_events_by_session(state, session_id)
        .await
        .map_err(text)?;
    let Some(active) = SessionProjection::fold(&events).and_then(|projection| projection.active_turn_id)
    else {
        return Ok(Vec::new());
    };
    Ok(events
        .iter()
        .find_map(|event| match &event.kind {
            SessionEventKind::TurnStarted {
                turn_id, prompt, ..
            } if *turn_id == active => Some(prior_work(prompt)),
            _ => None,
        })
        .unwrap_or_default())
}

/// The task `task_id` while it is still one to work in: not archived nor
/// completed.
pub async fn live_task(state: &SessionCommandState, task_id: &str) -> Option<Workspace> {
    let repo = SqliteWorkspaceRepo::open(state.db_path()).ok()?;
    let workspace = WorkspaceRepo::get_workspace(&repo, &WorkspaceId(task_id.to_string()))
        .await
        .ok()??;
    matches!(
        workspace.state,
        WorkspaceState::Ready | WorkspaceState::SetupPending | WorkspaceState::Initializing
    )
    .then_some(workspace)
}

/// The folder the task works in.
pub fn folder_of(workspace: &Workspace) -> String {
    workspace
        .worktree_path
        .clone()
        .unwrap_or_else(|| workspace.root_path.clone())
}

/// The branch the task's folder is on; empty when git cannot say, or while
/// the worktree is detached (DCC names its branch when the work is sent).
pub async fn branch_of(workspace: &Workspace) -> String {
    let folder = folder_of(workspace);
    tokio::task::spawn_blocking(move || current_branch(Path::new(&folder)))
        .await
        .unwrap_or_default()
}

fn current_branch(folder: &Path) -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(folder)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|branch| !branch.is_empty() && branch != "HEAD")
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::project::ProjectId;

    fn task(id: &str, state: WorkspaceState) -> Workspace {
        Workspace {
            id: WorkspaceId(id.to_string()),
            project_id: ProjectId("p-loja".to_string()),
            name: Some("Cupom".to_string()),
            root_path: "/loja".to_string(),
            base_branch: "main".to_string(),
            worktree_path: Some(format!("/wt/{id}")),
            source: None,
            state,
            setup_report: None,
            pinned_at: None,
            snoozed_until: None,
            reopened_at: None,
            created_at: "2026-12-15T10:00:00Z".to_string(),
            updated_at: "2026-12-15T10:00:00Z".to_string(),
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn only_a_task_still_open_is_continued() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let state = SessionCommandState::new_headless(root.join("state.sqlite"), root.join("app"));
        let repo = SqliteWorkspaceRepo::open(state.db_path()).unwrap();
        for (id, at) in [("open", WorkspaceState::Ready), ("gone", WorkspaceState::Archived), ("done", WorkspaceState::Completed)] {
            repo.save_workspace(&task(id, at)).await.unwrap();
        }
        let open = live_task(&state, "open").await.expect("an open task is continued");
        assert_eq!(folder_of(&open), "/wt/open");
        assert!(live_task(&state, "gone").await.is_none());
        assert!(live_task(&state, "done").await.is_none());
        assert!(live_task(&state, "nunca").await.is_none());
        // Outside a turn there is nothing carried.
        assert!(carried_now(&state, &SessionId("s".into())).await.unwrap().is_empty());
    }

    #[test]
    fn the_branch_is_read_from_the_folder_and_empty_outside_git() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(current_branch(dir.path()), "");
        let run = |args: &[&str]| {
            assert!(std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap()
                .status
                .success());
        };
        run(&["init", "-q", "-b", "cupom-checkout"]);
        run(&["commit", "-q", "--allow-empty", "-m", "first"]);
        assert_eq!(current_branch(dir.path()), "cupom-checkout");
    }
}
