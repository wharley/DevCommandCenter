//! Tasks agents opened, and which of them can be sent as they stand: read
//! the same way by the app's window and by the server of a computer without
//! one (commit, push and pull request where the person granted it).

use std::collections::HashMap;

use super::delegation::Delegation;
use super::workspace_git::{WorkspaceGitStatusOutput, WorkspacePrStatusOutput};

/// A task an agent opened from one of its conversations, and from which:
/// the team room shows it running in that conversation's room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedTask {
    pub agent_id: String,
    pub session_id: String,
    /// The task's own conversation, where its turns run.
    pub task_session_id: Option<String>,
    /// Another teammate's task this one continued (`agent_chain_work`):
    /// "→ Frontend continuou na tarefa" instead of "está nisso".
    pub continued: bool,
}

/// The delegations oldest first, so the last one into a task wins: a task
/// a second teammate continued (`agent_chain_work`) is theirs now, its card
/// in their conversation. The repository lists them newest first.
pub fn oldest_first(delegations: &[Delegation]) -> Vec<&Delegation> {
    let mut sorted: Vec<&Delegation> = delegations.iter().collect();
    sorted.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    sorted
}

/// Task id → who opened it (or continued it last) and from which
/// conversation; `owner` is each agent conversation's agent.
pub fn opened_tasks(
    owner: &HashMap<&str, &str>,
    delegations: &[Delegation],
) -> HashMap<String, OpenedTask> {
    let mut tasks: HashMap<String, OpenedTask> = HashMap::new();
    for delegation in oldest_first(delegations) {
        let Some(task) = delegation
            .budget
            .new_task
            .as_ref()
            .and_then(|target| target.workspace_id.clone())
        else {
            continue;
        };
        let parent = delegation.parent_session_id.0.as_str();
        let Some(agent) = owner.get(parent) else {
            continue;
        };
        let continued = tasks
            .get(&task)
            .is_some_and(|before| before.agent_id != *agent || before.continued);
        tasks.insert(
            task,
            OpenedTask {
                agent_id: agent.to_string(),
                session_id: parent.to_string(),
                task_session_id: delegation.child_session_id.as_ref().map(|id| id.0.clone()),
                continued,
            },
        );
    }
    tasks
}

/// Whether the checkout can be sent as it stands, and whether its pull
/// request exists: local changes, a remote, no merge or conflict under
/// way, and a pull request that is open or not there yet.
pub fn sendable(
    git: &WorkspaceGitStatusOutput,
    request: Option<&WorkspacePrStatusOutput>,
) -> Option<bool> {
    let dirty = !git.staged.is_empty() || !git.unstaged.is_empty();
    if !dirty || !git.has_remote || git.merge_in_progress || git.conflict_count > 0 {
        return None;
    }
    let request = request.filter(|pr| pr.number.is_some());
    match request.and_then(|pr| pr.state.as_deref()) {
        None => Some(request.is_some()),
        Some(state) if state.eq_ignore_ascii_case("open") => Some(true),
        // Merged or closed: what changed since is the person's to decide.
        Some(_) => None,
    }
}

/// One per state of a task's changes, so each is sent once.
pub fn changes_key(task_id: &str, git: &WorkspaceGitStatusOutput) -> String {
    format!(
        "{task_id}:{}:{}:{}",
        git.staged_fingerprint,
        git.staged.len(),
        git.unstaged.len()
    )
}
