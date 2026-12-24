//! "Na fila" (Synara's parallel tasks): the agents keep at most the
//! person's limit of tasks running at once (`agent_triggers::task_limit`).
//! A task that would start past it waits queued — its card says so — and
//! starts by itself, oldest first, when a running task ends its turn. A task
//! counts while its conversation has a turn running; one between turns,
//! waiting for the person, takes no place.

use chrono::Utc;
use dcc_core::domain::delegation::{Delegation, DelegationId, DelegationKind, DelegationStatus};
use dcc_core::domain::session::SessionProjection;
use dcc_core::ports::{DelegationRepo, SessionEventRepo};

use crate::agent_triggers::AgentTriggers;
use crate::state::SessionCommandState;

const TRIGGERS_FILE: &str = "agent-triggers.json";

/// One start of the queue at a time: two tasks ending together start one
/// each, not the same one twice.
fn starting() -> &'static tokio::sync::Mutex<()> {
    static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &STARTING
}

/// The person's limit.
pub fn limit(state: &SessionCommandState) -> usize {
    let triggers = state
        .db_path()
        .parent()
        .map(|dir| AgentTriggers::load(dir.join(TRIGGERS_FILE)))
        .unwrap_or_default();
    triggers.task_limit()
}

/// Whether a task an agent opened is running now.
async fn runs(state: &SessionCommandState, task: &Delegation) -> bool {
    let Some(child) = task.child_session_id.as_ref() else {
        // Starting: it has a place already.
        return true;
    };
    SessionEventRepo::list_events_by_session(state, child)
        .await
        .ok()
        .and_then(|events| SessionProjection::fold(&events))
        .and_then(|projection| projection.active_turn_id)
        .is_some()
}

fn agent_task(task: &Delegation) -> bool {
    task.kind == DelegationKind::Task && task.budget.new_task.is_some()
}

/// The agents' tasks running now.
pub async fn running(state: &SessionCommandState) -> usize {
    let Ok(open) = DelegationRepo::list_delegations_by_status(state, DelegationStatus::Running).await
    else {
        return 0;
    };
    let mut count = 0;
    for task in open.iter().filter(|task| agent_task(task)) {
        if runs(state, task).await {
            count += 1;
        }
    }
    count
}

/// Whether one more would pass the limit.
pub async fn full(state: &SessionCommandState) -> bool {
    running(state).await >= limit(state)
}

/// The proposal waits in the queue instead of starting.
pub async fn hold(state: &SessionCommandState, id: &DelegationId) -> Result<Delegation, String> {
    DelegationRepo::update_delegation_status(state, id, DelegationStatus::Queued, Utc::now().to_rfc3339())
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("task not found: {}", id.0))
}

/// What the agent is told when its task waits.
pub const QUEUED_NOTE: &str = "The task is queued: the person's limit of tasks running at once is reached. It starts by itself when one of them ends its turn, and then DCC sends you its [DCC] statuses. Tell the person it is in the queue and end your turn.";

/// Starts the queued tasks, oldest first, while there is room.
pub async fn start_next(state: &SessionCommandState) {
    let Ok(_one) = starting().try_lock() else {
        return;
    };
    let Ok(mut queued) =
        DelegationRepo::list_delegations_by_status(state, DelegationStatus::Queued).await
    else {
        return;
    };
    queued.retain(agent_task);
    queued.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    let room = limit(state).saturating_sub(running(state).await);
    for task in queued.into_iter().take(room) {
        // Back to a proposal, which starts as one the person started.
        let ready = DelegationRepo::update_delegation_status(
            state,
            &task.id,
            DelegationStatus::Draft,
            Utc::now().to_rfc3339(),
        )
        .await;
        if ready.is_err() {
            continue;
        }
        if let Err(error) = crate::delegation_runtime::start_task_proposal(state, &task.id, None).await {
            eprintln!("[DCC] queued task {} did not start: {error}", task.id.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, status: &str, new_task: bool, at: &str) -> Delegation {
        let target = new_task.then(|| {
            serde_json::json!({
                "projectId": "p", "project": "Checkout", "rootPath": "/w", "baseBranch": "main",
                "worktree": true, "workspaceId": null
            })
        });
        serde_json::from_value(serde_json::json!({
            "id": id,
            "parentSessionId": "parent",
            "parentTurnId": null,
            "childSessionId": null,
            "workspaceId": "workspace",
            "targetProviderId": "codex",
            "mode": "implement",
            "status": status,
            "prompt": "x",
            "contextPolicy": { "type": "minimal" },
            "budget": {
                "turnLimit": null, "timeoutSeconds": null, "allowFileEdits": true,
                "sharedCheckout": true, "newTask": target
            },
            "resultSummary": null,
            "diffSummary": null,
            "validationSummary": null,
            "createdAt": at,
            "updatedAt": at,
            "kind": "task"
        }))
        .expect("delegation")
    }

    #[tokio::test(flavor = "current_thread")]
    async fn past_the_limit_a_task_waits_and_only_agents_tasks_count() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let state = SessionCommandState::new_headless(root.join("state.sqlite"), root.join("app"));
        AgentTriggers::load(root.join(TRIGGERS_FILE)).set_task_limit(2);
        use dcc_core::domain::project::ProjectId;
        use dcc_core::domain::session::{Session, SessionId, SessionState};
        use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};
        use dcc_core::ports::{SessionRepo, WorkspaceRepo};
        dcc_infra::db::SqliteWorkspaceRepo::open(root.join("state.sqlite"))
            .unwrap()
            .save_workspace(&Workspace {
                id: WorkspaceId("workspace".into()),
                project_id: ProjectId("project".into()),
                name: None,
                root_path: "/workspace".into(),
                base_branch: "main".into(),
                worktree_path: None,
                source: None,
                state: WorkspaceState::Ready,
                setup_report: None,
                pinned_at: None,
                snoozed_until: None,
                reopened_at: None,
                created_at: "2026-12-15T10:00:00Z".into(),
                updated_at: "2026-12-15T10:00:00Z".into(),
            })
            .await
            .unwrap();
        SessionRepo::save_session(
            &state,
            &Session {
                id: SessionId("parent".into()),
                project_id: ProjectId("project".into()),
                workspace_id: WorkspaceId("workspace".into()),
                additional_workspace_ids: Vec::new(),
                provider_id: "codex".into(),
                model: None,
                provider_runtime: None,
                working_directory_override: None,
                state: SessionState::Active,
                created_at: "2026-12-15T10:00:00Z".into(),
                updated_at: "2026-12-15T10:00:00Z".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(limit(&state), 2);
        // Starting (no conversation yet) takes a place; a task the person
        // proposed in a project (no new task) does not count here.
        for delegation in [
            task("a", "running", true, "2026-12-15T10:00:00Z"),
            task("b", "running", false, "2026-12-15T10:01:00Z"),
        ] {
            DelegationRepo::save_delegation(&state, &delegation).await.unwrap();
        }
        assert_eq!(running(&state).await, 1);
        assert!(!full(&state).await);
        DelegationRepo::save_delegation(&state, &task("c", "running", true, "2026-12-15T10:02:00Z"))
            .await
            .unwrap();
        assert!(full(&state).await);
        DelegationRepo::save_delegation(&state, &task("d", "draft", true, "2026-12-15T10:03:00Z"))
            .await
            .unwrap();
        let held = hold(&state, &DelegationId("d".into())).await.unwrap();
        assert_eq!(held.status, DelegationStatus::Queued);
        // Full: the queue does not start it.
        start_next(&state).await;
        let still = DelegationRepo::get_delegation(&state, &DelegationId("d".into()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(still.status, DelegationStatus::Queued);
    }
}
