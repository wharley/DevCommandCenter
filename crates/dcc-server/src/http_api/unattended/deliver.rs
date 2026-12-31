//! Sending a task an agent opened without asking, where the person granted
//! that for the agent and the project, as the app's window does it
//! (`deliver_auto`): commit, push and pull request through the delivery
//! routes' own functions, with text no model wrote. Each state of a task's
//! changes is tried once, written down before; what is refused is told to
//! the person (`agent_notices`) and the task waits for them. Only a task in
//! its own worktree, of one project, whose last turn ended by itself and
//! meets the project's rules. The merge is never here.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use dcc_core::domain::agent_news::opened_prompt;
use dcc_core::domain::task_delivery::{changes_key, opened_tasks, sendable, OpenedTask};
use dcc_core::domain::task_report::{report_state, report_task_id, ReportState};
use dcc_core::domain::workspace::Workspace;
use dcc_core::domain::workspace_git::WorkspacePrStatusOutput;
use dcc_infra::workspace_git::read_rail_git_status;
use dcc_tauri::commands::forge_commands::{workspace_pr_status_with_state, WorkspacePrStatusInput};
use dcc_tauri::commands::workspace_delivery::{
    delivery_commit_reviewed, delivery_create_request, delivery_prepare_commit, delivery_summary,
    DeliveryError, DeliveryRequestInput, DeliveryReviewedCommitInput,
};

use super::super::agent_clock::with_triggers;
use super::super::test_proof::delivered_alone;
use super::super::HttpBackend;
use super::marks::Phase;
use super::rules::{ended_turn, is_open, reviewer_sessions};
use super::told::{may_hear, tell};
use super::Unattended;
use crate::agent_notices::{self, NoticeKind};
use crate::task_list::TaskList;

/// The tasks being sent now.
#[derive(Default)]
pub(super) struct Sending(Mutex<HashSet<String>>);

impl Sending {
    /// False when it is being sent already.
    fn begin(&self, task: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|mut sending| sending.insert(task.to_string()))
    }

    fn end(&self, task: &str) {
        if let Ok(mut sending) = self.0.lock() {
            sending.remove(task);
        }
    }
}

/// Task id → the agent that opened it.
fn opened(list: &TaskList) -> HashMap<String, OpenedTask> {
    let owner = list
        .agent_sessions
        .iter()
        .map(|session| {
            let binding = &session.binding;
            (binding.session_id.as_str(), binding.agent_id.as_str())
        })
        .collect();
    opened_tasks(&owner, &list.delegations)
}

fn name_of(list: &TaskList, agent_id: &str) -> String {
    list.team
        .iter()
        .flatten()
        .find(|agent| agent.id == agent_id)
        .map(|agent| agent.name.clone())
        .unwrap_or_default()
}

/// The name of the agent that opened `task`; empty for the person's.
pub(super) fn opener_name(list: &TaskList, task: &str) -> String {
    opened(list)
        .get(task)
        .map(|opened| name_of(list, &opened.agent_id))
        .unwrap_or_default()
}

/// The task, with the agent it is sent for.
#[derive(Clone, Debug)]
pub(super) struct Ready {
    pub task: Workspace,
    pub agent_id: String,
    pub root: String,
    pub ended_at: String,
    /// The turn the project's rules have to be met on.
    pub turn: String,
}

/// The tasks whose work an agent finished, grants and rules aside.
pub(super) fn finished(list: &TaskList) -> Vec<Ready> {
    let reviewer = reviewer_sessions(list);
    let opened = opened(list);
    let several: HashSet<&str> = list
        .bundles
        .iter()
        .filter(|bundle| bundle.members.len() > 1)
        .flat_map(|bundle| &bundle.members)
        .map(|member| member.workspace_id.0.as_str())
        .collect();
    list.workspaces
        .iter()
        .filter(|task| is_open(task) && !several.contains(task.id.0.as_str()))
        .filter_map(|task| {
            let id = task.id.0.as_str();
            let opened = opened.get(id)?;
            // One in the project's checkout would be committed on whatever
            // branch is checked out there.
            let root = task.worktree_path.clone()?;
            let sessions = list.sessions.get(id)?;
            let turn = ended_turn(sessions, &reviewer)?;
            (opened.task_session_id.as_deref() == Some(turn.session_id.as_str())).then_some(())?;
            list.delegations.iter().find(|delegation| {
                report_task_id(delegation).as_deref() == Some(id)
                    && report_state(delegation) == ReportState::TurnEnded
            })?;
            Some(Ready {
                task: task.clone(),
                agent_id: opened.agent_id.clone(),
                root,
                turn: turn.key(),
                ended_at: turn.ended_at,
            })
        })
        .collect()
}

pub(super) async fn due(backend: &Arc<HttpBackend>, state: &Arc<Unattended>, list: &TaskList) {
    for ready in finished(list) {
        let id = ready.task.id.0.clone();
        let granted = with_triggers(backend, |triggers| {
            triggers.may_deliver(&ready.agent_id, &ready.task.project_id.0, &ready.ended_at)
        });
        let meets_rules = state.marks(|marks| {
            marks
                .rule(&id)
                .is_some_and(|mark| mark.turn == ready.turn && mark.phase == Phase::Met)
        });
        if granted != Some(true) || !meets_rules || !state.deliveries.begin(&id) {
            continue;
        }
        let agent = name_of(list, &ready.agent_id);
        let (backend, state) = (backend.clone(), state.clone());
        // Apart: a project's checks before a push may take minutes.
        crate::runtime::spawn(async move {
            deliver(&backend, &state, &ready, &agent).await;
            state.deliveries.end(&id);
        });
    }
}

async fn request_of(
    backend: &HttpBackend,
    ready: &Ready,
    branch: Option<String>,
) -> Result<Option<WorkspacePrStatusOutput>, String> {
    let input = WorkspacePrStatusInput {
        workspace_root: ready.root.clone(),
        branch,
        forge_login: None,
    };
    workspace_pr_status_with_state(&backend.workspace, input)
        .await
        .map(|request| Some(request).filter(|request| request.number.is_some()))
}

async fn deliver(backend: &Arc<HttpBackend>, state: &Unattended, ready: &Ready, agent: &str) {
    let id = ready.task.id.0.as_str();
    let root = ready.root.clone();
    let git = match tokio::task::spawn_blocking(move || read_rail_git_status(&root)).await {
        Ok(Ok(git)) => git,
        _ => return,
    };
    let key = changes_key(id, &git);
    // Nothing to send, or tried as it stands: the forge is not asked.
    if sendable(&git, None).is_none() || state.marks(|marks| marks.was_tried(&key)) {
        return;
    }
    let request = match request_of(backend, ready, git.current_branch.clone()).await {
        Ok(request) => request,
        // Out of reach: looked at again with the next search.
        Err(error) => return eprintln!("[DCC][unattended] pull request of {id}: {error}"),
    };
    state.marks(|marks| marks.try_once(&key));
    let Some(has_request) = sendable(&git, request.as_ref()) else {
        return;
    };
    let kind = match send(backend, id, has_request).await {
        Ok(()) if has_request => NoticeKind::Pushed,
        Ok(()) => NoticeKind::Opened,
        // Something moved in the checkout meanwhile: its next turn's end is
        // another state, tried then.
        Err(DeliveryError::Stale) => return,
        Err(error) => NoticeKind::NotDelivered {
            error: error.to_string(),
        },
    };
    let opened = kind == NoticeKind::Opened;
    if opened || kind == NoticeKind::Pushed {
        // No window here says which language the person reads.
        if let Err(error) = delivered_alone(backend, id, Default::default()).await {
            eprintln!("[DCC][unattended] test result of {id}: {error}");
        }
    }
    let name = ready.task.name.as_deref().unwrap_or_default();
    agent_notices::add(&state.app_data, (id, name), agent, kind, Utc::now());
    let note = with_triggers(backend, |triggers| triggers.deliver_note(&ready.agent_id))
        .unwrap_or_default();
    if !opened || note.is_empty() || !may_hear(backend, &ready.agent_id) {
        return;
    }
    // The person wrote what to do when it opens: the agent is told, with
    // its link.
    let request = request_of(backend, ready, git.current_branch).await;
    if let Some(url) = request.ok().flatten().and_then(|request| request.url) {
        tell(backend, &ready.agent_id, opened_prompt(name, &url, &note)).await;
    }
}

async fn send(backend: &HttpBackend, task: &str, has_request: bool) -> Result<(), DeliveryError> {
    let (workspace, sessions) = (&backend.workspace, &backend.sessions);
    if has_request {
        let commit = delivery_prepare_commit(workspace, sessions, task).await?;
        let input = DeliveryReviewedCommitInput {
            message: commit.subject,
            body: commit.body,
            staged_fingerprint: commit.staged_fingerprint,
            push: true,
        };
        return delivery_commit_reviewed(workspace, task, input).await;
    }
    let changes = delivery_summary(workspace, task).await?.changes_token;
    let input = DeliveryRequestInput {
        include_local_changes: true,
        changes_token: Some(changes),
        ..DeliveryRequestInput::default()
    };
    delivery_create_request(workspace, sessions, task, input).await
}
