//! Which of a task's conversations it opens on, the same wherever the task
//! lives (this computer or a machine that owns it).

use std::collections::HashSet;

use super::session::WorkspaceSessionSummary;

/// `effectiveSelectedSessionId` with nothing picked yet: the task's own
/// agent's conversation, newest first — not a delegated child's, and not the
/// Reviewer's (`reviewing`) nor one that only suggested a merge conflict's
/// resolution to the resolver: those open when asked for, or when they are
/// all the task has.
pub fn choose_session<'a>(
    summaries: &'a [WorkspaceSessionSummary],
    delegated: &HashSet<String>,
    reviewing: impl Fn(&str) -> bool,
) -> Option<&'a WorkspaceSessionSummary> {
    let visible = summaries
        .iter()
        .filter(|summary| summary.thread.archived_at.is_none());
    let first = visible.clone().next();
    let own = visible
        .clone()
        .filter(|summary| !delegated.contains(&summary.session.id.0));
    let resolver = |summary: &WorkspaceSessionSummary| {
        summary
            .last_turn_prompt
            .as_deref()
            .is_some_and(super::merge_conflict::agent::is_agent_resolution_prompt)
    };
    own.clone()
        .find(|summary| !reviewing(&summary.session.id.0) && !resolver(summary))
        .or_else(|| own.clone().next())
        .or(first)
}
