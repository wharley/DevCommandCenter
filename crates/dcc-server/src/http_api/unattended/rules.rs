//! The project rules' check when a task's turn ends, with no model
//! (`dcc_core::domain::project_rules_check`), as the app's window does it: a
//! turn that misses one goes back to the same conversation once; when the
//! turn DCC asked for still misses, the person is told and nothing is sent
//! again. Until its last turn meets them, a task is not delivered.

use std::collections::HashSet;
use std::sync::Arc;

use chrono::Utc;
use dcc_core::domain::agent::REVIEWER_PRESET;
use dcc_core::domain::attention::SessionActivityInput;
use dcc_core::domain::project_rules_check::{miss_prompt, unmet_in, RuleMiss};
use dcc_core::domain::session::WorkspaceSessionSummary;
use dcc_core::domain::workspace::{Workspace, WorkspaceState};
use dcc_infra::{project_rules, workspace_git};
use dcc_tauri::commands::session_commands::{last_turn_review_with_state, LastTurnReviewInput};

use super::super::HttpBackend;
use super::marks::{Phase, RuleMark};
use super::Unattended;
use crate::agent_notices::{self, NoticeKind};
use crate::task_list::TaskList;

/// The last turn a task ended, its conversations all at rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EndedTurn {
    pub session_id: String,
    pub ended_at: String,
}

impl EndedTurn {
    pub fn key(&self) -> String {
        format!("{}:{}", self.session_id, self.ended_at)
    }
}

/// None while a turn is open, and when the last one was stopped: what a
/// person interrupted is not finished. The Reviewer's read-only
/// conversations (`reviewer`) are not the task's turns.
pub(super) fn ended_turn(
    sessions: &[WorkspaceSessionSummary],
    reviewer: &HashSet<&str>,
) -> Option<EndedTurn> {
    let running = |summary: &WorkspaceSessionSummary| {
        SessionActivityInput::from_summary(summary).is_running()
    };
    if sessions.iter().any(running) {
        return None;
    }
    let last = sessions
        .iter()
        .filter(|summary| !reviewer.contains(summary.session.id.0.as_str()))
        .filter(|summary| summary.last_turn_started_at.is_some())
        .max_by(|left, right| left.last_turn_started_at.cmp(&right.last_turn_started_at))?;
    if last.last_turn_state.as_deref() != Some("completed") || last.usage_limit.is_some() {
        return None;
    }
    Some(EndedTurn {
        session_id: last.session.id.0.clone(),
        ended_at: last.last_turn_completed_at.clone()?,
    })
}

/// The Reviewer's conversations, whichever computer it lives on.
pub(super) fn reviewer_sessions(list: &TaskList) -> HashSet<&str> {
    list.agent_sessions
        .iter()
        .filter(|session| session.preset.as_deref() == Some(REVIEWER_PRESET))
        .map(|session| session.binding.session_id.as_str())
        .collect()
}

pub(super) fn is_open(task: &Workspace) -> bool {
    !matches!(
        task.state,
        WorkspaceState::Completed | WorkspaceState::Archived
    )
}

/// What a turn is owed, by what was already done about the task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owed {
    Nothing,
    /// `sent_back`: this is the turn DCC asked for.
    Check {
        sent_back: bool,
    },
}

pub(super) fn owed(mark: Option<&RuleMark>, turn: &str) -> Owed {
    match mark {
        Some(mark) if mark.turn == turn => Owed::Nothing,
        mark => Owed::Check {
            sent_back: mark.is_some_and(|mark| mark.phase == Phase::SentBack),
        },
    }
}

/// The rules the turn missed. What starts a check is what the turn changed
/// (everything not committed, when its capture is not there or when this is
/// the turn DCC asked for); what meets it may be anywhere not committed.
async fn misses(
    backend: &HttpBackend,
    task: &Workspace,
    turn: &EndedTurn,
    sent_back: bool,
) -> Result<Vec<RuleMiss>, String> {
    let root = task.worktree_path.clone().unwrap_or(task.root_path.clone());
    let project = task.root_path.clone();
    let (rules, present) = tokio::task::spawn_blocking(move || {
        let rules = project_rules::load_rules(project_rules::rules_source(&root, &project));
        if !rules.iter().any(|rule| rule.has_check()) {
            return Ok((Vec::new(), Vec::new()));
        }
        let status = workspace_git::read_rail_git_status(&root)?;
        let present: Vec<String> = status
            .staged
            .iter()
            .chain(&status.unstaged)
            .map(|entry| entry.path.clone())
            .collect();
        Ok::<_, String>((rules, present))
    })
    .await
    .map_err(|error| error.to_string())??;
    if rules.is_empty() {
        return Ok(Vec::new());
    }
    let input = LastTurnReviewInput {
        session_id: turn.session_id.clone(),
        workspace_id: task.id.0.clone(),
        turn_id: None,
    };
    let review = match sent_back {
        true => None,
        false => last_turn_review_with_state(&backend.sessions, input)
            .await
            .ok()
            .flatten(),
    };
    let touched = review
        .map(|review| review.files.into_iter().map(|file| file.path).collect())
        .unwrap_or_else(|| present.clone());
    Ok(unmet_in(&rules, &touched, &present))
}

/// Checks each turn that ended since the last look, once.
pub(super) async fn check(backend: &Arc<HttpBackend>, state: &Arc<Unattended>, list: &TaskList) {
    let reviewer = reviewer_sessions(list);
    state.marks(|marks| {
        marks.keep_rules(|task| list.workspaces.iter().any(|known| known.id.0 == task))
    });
    for task in list.workspaces.iter().filter(|task| is_open(task)) {
        let sessions = list.sessions.get(&task.id.0).map_or(&[][..], Vec::as_slice);
        let Some(turn) = ended_turn(sessions, &reviewer) else {
            continue;
        };
        let (id, key) = (task.id.0.as_str(), turn.key());
        let step = state.marks(|marks| match marks.is_old(&turn.ended_at) {
            true => Owed::Nothing,
            false => owed(marks.rule(id), &key),
        });
        let Owed::Check { sent_back } = step else {
            continue;
        };
        let missed = match misses(backend, task, &turn, sent_back).await {
            Ok(missed) => missed,
            // Looked at again the next time; it is not delivered meanwhile.
            Err(error) => {
                eprintln!("[DCC][unattended] rules of {id}: {error}");
                continue;
            }
        };
        if missed.is_empty() {
            state.marks(|marks| marks.set_rule(id, &key, Phase::Met));
            continue;
        }
        let told = || {
            state.marks(|marks| marks.set_rule(id, &key, Phase::Told));
            let rules = missed.iter().map(|miss| miss.title.clone()).collect();
            agent_notices::add(
                &state.app_data,
                (id, task.name.as_deref().unwrap_or_default()),
                &super::deliver::opener_name(list, id),
                NoticeKind::RulesMissed { rules },
                Utc::now(),
            );
        };
        if sent_back {
            told();
            continue;
        }
        // Marked first: a send that fails is not repeated.
        state.marks(|marks| marks.set_rule(id, &key, Phase::SentBack));
        let prompt = miss_prompt(&missed);
        if let Err(error) = super::super::review_fix::send(backend, &turn.session_id, &prompt).await
        {
            eprintln!("[DCC][unattended] rules of {id} not sent back: {error}");
            told();
        }
    }
}
