//! The last turn each task ended, as the sidebar's rows read it: for the
//! shell to check the project's rules on it (`shell::rules_check`). The
//! Reviewer's read-only conversations in a task are not the task's turns.

use crate::data::agents::REVIEWER_PRESET;
use crate::data::time::parse_ms;

use super::Sidebar;

/// A task whose conversations are all at rest, and the one that ended last.
#[derive(Clone, Debug, PartialEq)]
pub struct EndedTurn {
    pub task_id: String,
    pub task_name: String,
    /// Its checkout: the worktree, else the project's folder.
    pub root: String,
    /// The project's folder, where rules not committed yet live.
    pub project_root: String,
    pub session_id: String,
    pub ended_at: String,
    pub ended_ms: i64,
}

impl Sidebar {
    pub fn ended_turns(&self) -> Vec<EndedTurn> {
        let data = &self.state.data;
        // Whichever computer the Reviewer lives on.
        let reviewer_sessions: Vec<&str> = self
            .everyone()
            .filter(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET))
            .flat_map(|agent| {
                agent
                    .sessions
                    .iter()
                    .map(|session| session.session_id.as_str())
            })
            .collect();
        data.tasks
            .iter()
            .filter_map(|task| {
                let activity = data.activities.get(&task.id)?;
                if activity.is_turn_open() {
                    return None;
                }
                let (session_id, ended_at, ended_ms) = activity
                    .completed_by_session
                    .iter()
                    .filter(|(session, _)| !reviewer_sessions.contains(&session.as_str()))
                    .filter_map(|(session, at)| Some((session, at, parse_ms(at)?)))
                    .max_by_key(|(_, _, ms)| *ms)?;
                Some(EndedTurn {
                    task_id: task.id.clone(),
                    task_name: task.name.clone(),
                    root: task
                        .worktree_path
                        .clone()
                        .unwrap_or_else(|| task.root_path.clone()),
                    project_root: task.root_path.clone(),
                    session_id: session_id.clone(),
                    ended_at: ended_at.clone(),
                    ended_ms,
                })
            })
            .collect()
    }
}
