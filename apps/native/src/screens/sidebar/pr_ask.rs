//! What the pull request cards (`data::pr_ask`) read of a task an agent
//! opened, from the rows the sidebar already keeps: the worktree, the
//! task's own conversation and how its last turn ended, and the git and
//! pull request state the rail read (`git_watch`). No git, no forge.

use chrono::{DateTime, Utc};
use dcc_core::domain::attention::AgentActivityState;

use super::Sidebar;
use crate::data::pr_ask::{AskFacts, GitFacts, PrFacts};

/// A task's facts and whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskAsk {
    pub facts: AskFacts,
    pub agent_id: String,
    pub project_id: String,
    pub project_name: String,
    /// The task's branch: git's when read, else the one it was made on
    /// (a completed task's worktree is gone and git is no longer read).
    pub branch: String,
    /// When its own conversation's turn ended, as stored.
    pub ended_at: String,
    /// The worktree, where the forge is read from.
    pub root: String,
}

impl Sidebar {
    /// None for a task no agent opened, or not read yet. `committed`: the
    /// branch has commits of its own (the change card read them).
    pub(crate) fn task_ask(&self, task_id: &str, committed: bool) -> Option<TaskAsk> {
        let data = &self.state.data;
        let task = self.state.task(task_id)?;
        let opened = data.opened_tasks.get(task_id)?;
        let activity = data.activities.get(task_id);
        let ended_at = opened
            .task_session_id
            .as_deref()
            .and_then(|session| activity?.session_completed_at(session))
            .unwrap_or_default()
            .to_string();
        let snapshot = self.state.git.get(task_id);
        let git = snapshot
            .and_then(|snapshot| snapshot.git.as_ref())
            .map(|git| GitFacts {
                branch: git
                    .current_branch
                    .clone()
                    .unwrap_or_else(|| task.branch.clone()),
                has_remote: git.has_remote,
                busy: git.merge_in_progress || git.conflict_count > 0,
                has_work: !git.staged.is_empty()
                    || !git.unstaged.is_empty()
                    || git.ahead_of_remote_count > 0
                    || committed,
            });
        let pr = snapshot
            .and_then(|snapshot| snapshot.pr.as_ref())
            .and_then(|pr| {
                Some(PrFacts {
                    number: pr.number?,
                    state: pr.state.clone(),
                    draft: pr.is_draft,
                    head_branch: pr.head_branch.clone(),
                    base_branch: pr.base_branch.clone(),
                    url: pr.url.clone(),
                })
            });
        let project_name = self
            .projects()
            .iter()
            .find(|project| project.project_id == task.project_id)
            .map(|project| project.display_name.clone())
            .unwrap_or_default();
        Some(TaskAsk {
            facts: AskFacts {
                own_worktree: task.worktree_path.is_some() && task.member_workspace_ids.len() <= 1,
                turn_open: activity.is_some_and(|activity| activity.is_turn_open()),
                completed: activity.is_some_and(|activity| {
                    activity.activity.state == AgentActivityState::Completed
                }),
                ended_at: DateTime::parse_from_rfc3339(&ended_at)
                    .ok()
                    .map(|at| at.with_timezone(&Utc)),
                asked_again: false,
                delivers_itself: false,
                base_branch: task.base_branch.clone(),
                git,
                pr,
            },
            agent_id: opened.agent_id.clone(),
            project_id: task.project_id.clone(),
            project_name,
            branch: snapshot
                .and_then(|snapshot| snapshot.git.as_ref())
                .and_then(|git| git.current_branch.clone())
                .unwrap_or_else(|| task.branch.clone()),
            ended_at,
            root: task
                .worktree_path
                .clone()
                .unwrap_or_else(|| task.root_path.clone()),
        })
    }
}
