//! Each paired machine's tasks as the menu bar and the agent's overview
//! list them (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F4): from the lists the
//! server follows (`http_api::machine_lists`), never from a copy here and
//! with no call to the machine. The same rules as this computer's own
//! (`menu_bar_snapshot::read_local_tasks`): one task per workspace, the
//! conversation needing the person first, then a running one, then the
//! newest; the agents' homes and archived or finished tasks are left out.

use std::collections::HashMap;

use dcc_core::domain::session::WorkspaceSessionSummary;
use dcc_core::domain::workspace::WorkspaceState;

use crate::http_api::machine_lists::{lists, MachineTasks};
use crate::menu_bar_snapshot::Task;

/// Every paired machine's tasks.
pub(crate) fn machine_tasks() -> Vec<Task> {
    lists().all().iter().flat_map(tasks_of).collect()
}

fn priority(status: &str) -> u8 {
    match status {
        "permission" | "input" => 0,
        "running" => 1,
        _ => 2,
    }
}

/// One machine's tasks.
pub(crate) fn tasks_of(machine: &MachineTasks) -> Vec<Task> {
    let list = &machine.list;
    let projects: HashMap<&str, &str> = list
        .repositories
        .iter()
        .map(|repository| {
            let label = repository
                .display_name
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or(&repository.name);
            (repository.project_id.0.as_str(), label)
        })
        .collect();
    let mut tasks: HashMap<String, Task> = HashMap::new();
    for workspace in &list.workspaces {
        if matches!(
            workspace.state,
            WorkspaceState::Archived | WorkspaceState::Completed
        ) || workspace.project_id.0.starts_with("dcc-agent-")
        {
            continue;
        }
        let id = workspace.id.0.clone();
        for summary in list.sessions.get(&id).into_iter().flatten() {
            if summary.thread.archived_at.is_some() {
                continue;
            }
            let Some((status, updated_at)) = status_of(summary) else {
                continue;
            };
            let title = workspace
                .name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| summary.thread.title.clone());
            let project = projects
                .get(workspace.project_id.0.as_str())
                .map(|label| label.to_string())
                .unwrap_or_else(|| workspace.root_path.clone());
            let task = Task {
                workspace_id: id.clone(),
                session_id: summary.session.id.0.clone(),
                title,
                project,
                status: status.into(),
                updated_at,
                machine: Some(machine.name.clone()),
            };
            let replace = tasks.get(&id).is_none_or(|old| {
                priority(&task.status) < priority(&old.status)
                    || (priority(&task.status) == priority(&old.status)
                        && task.updated_at > old.updated_at)
            });
            if replace {
                tasks.insert(id.clone(), task);
            }
        }
    }
    tasks.into_values().collect()
}

/// What a conversation's latest turn is doing, and since when; none before
/// its first turn.
fn status_of(summary: &WorkspaceSessionSummary) -> Option<(&'static str, String)> {
    let state = summary.last_turn_state.as_deref()?;
    let started = summary.last_turn_started_at.clone();
    let status = match (state, summary.last_turn_awaiting_user.as_deref()) {
        ("running", Some("permission")) => "permission",
        ("running", Some(_)) => "input",
        ("running", None) => "running",
        ("completed", _) => "completed",
        ("aborted", _) => "aborted",
        _ => return None,
    };
    let updated_at = summary
        .last_turn_completed_at
        .clone()
        .filter(|_| status == "completed" || status == "aborted")
        .or(started)
        .unwrap_or_else(|| summary.session.updated_at.clone());
    Some((status, updated_at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_api::machine_lists::Reach;
    use crate::task_list::TaskList;
    use dcc_core::domain::project::ProjectId;
    use dcc_core::domain::session::{Session, SessionId, SessionProjection, SessionState};
    use dcc_core::domain::thread::{Thread, ThreadId};
    use dcc_core::domain::workspace::{Workspace, WorkspaceId};

    fn workspace(id: &str, state: WorkspaceState) -> Workspace {
        Workspace {
            id: WorkspaceId(id.into()),
            project_id: ProjectId("p".into()),
            name: Some(format!("tarefa {id}")),
            root_path: "/home/dcc/repo".into(),
            base_branch: "main".into(),
            worktree_path: None,
            source: None,
            state,
            setup_report: None,
            pinned_at: None,
            snoozed_until: None,
            reopened_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn conversation(
        id: &str,
        task: &str,
        state: Option<&str>,
        awaiting: Option<&str>,
        started: &str,
    ) -> WorkspaceSessionSummary {
        let session = Session {
            id: SessionId(id.into()),
            project_id: ProjectId("p".into()),
            workspace_id: WorkspaceId(task.into()),
            additional_workspace_ids: Vec::new(),
            provider_id: "claude_code".into(),
            model: None,
            provider_runtime: None,
            working_directory_override: None,
            state: SessionState::Active,
            created_at: String::new(),
            updated_at: String::new(),
        };
        WorkspaceSessionSummary {
            thread: Thread {
                id: ThreadId(format!("t-{id}")),
                project_id: ProjectId("p".into()),
                session_id: Some(SessionId(id.into())),
                title: String::new(),
                archived_at: None,
            },
            projection: SessionProjection {
                session_id: SessionId(id.into()),
                project_id: ProjectId("p".into()),
                workspace_id: WorkspaceId(task.into()),
                provider_id: "claude_code".into(),
                model: None,
                state: SessionState::Active,
                active_turn_id: None,
                turn_count: 1,
                checkpoint_count: 0,
                created_at: String::new(),
                updated_at: String::new(),
            },
            session,
            last_turn_prompt: None,
            last_turn_state: state.map(str::to_string),
            last_turn_started_at: Some(started.into()),
            last_turn_completed_at: None,
            last_turn_awaiting_user: awaiting.map(str::to_string),
            last_turn_awaiting_since: None,
            usage_limit: None,
            goal: None,
        }
    }

    #[test]
    fn a_machines_task_shows_what_its_conversation_needs() {
        let mut list = TaskList::default();
        list.workspaces
            .push(workspace("w-1", WorkspaceState::Ready));
        list.workspaces
            .push(workspace("w-2", WorkspaceState::Archived));
        list.workspaces
            .push(workspace("w-3", WorkspaceState::Ready));
        list.sessions.insert(
            "w-1".into(),
            vec![
                conversation("s-1", "w-1", Some("running"), None, "2026-12-18T01:00:00Z"),
                conversation(
                    "s-2",
                    "w-1",
                    Some("running"),
                    Some("permission"),
                    "2026-12-18T00:00:00Z",
                ),
            ],
        );
        list.sessions.insert(
            "w-2".into(),
            vec![conversation(
                "s-3",
                "w-2",
                Some("running"),
                None,
                "2026-12-18T02:00:00Z",
            )],
        );
        // No turn yet: not a task the menu bar lists.
        list.sessions.insert(
            "w-3".into(),
            vec![conversation(
                "s-4",
                "w-3",
                None,
                None,
                "2026-12-18T03:00:00Z",
            )],
        );
        let tasks = tasks_of(&MachineTasks {
            machine: "m-1".into(),
            name: "VPS".into(),
            reach: Reach::Online,
            read_at: None,
            list,
        });
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].session_id, "s-2");
        assert_eq!(tasks[0].status, "permission");
        assert_eq!(tasks[0].title, "tarefa w-1");
        assert_eq!(tasks[0].machine.as_deref(), Some("VPS"));
    }
}
