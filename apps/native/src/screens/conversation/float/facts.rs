//! What a floating conversation says of its task: how its last turn is
//! going, for how long, and the files that turn changed.

use std::collections::HashSet;

use dcc_core::domain::timeline::activity::{
    ToolKind, classify_tool_action, diff_stats, turn_duration_ms,
};
use dcc_core::domain::timeline::{Annotation, Role, TimelineMessage};

use super::super::ConversationView;
use crate::data::conversation::Conversation;
use crate::data::time;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Created; no word from the agent yet.
    Starting,
    /// For this long, in milliseconds.
    Working(i64),
    /// On the person: a permission or a question.
    Waiting,
    /// After this long, when the turn says.
    Finished(Option<i64>),
    /// Stopped short, by the person or by an error.
    Stopped,
}

pub(crate) struct Facts {
    pub phase: Phase,
    pub title: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

fn last_turn(data: &Conversation) -> Option<&TimelineMessage> {
    data.rows
        .iter()
        .rev()
        .find(|row| row.role == Role::Assistant)
}

pub(super) fn phase(data: &Conversation, since: Option<i64>, now: i64) -> Phase {
    if data.waiting || super::first_permission(data).is_some() {
        return Phase::Waiting;
    }
    if data.running {
        return since.map_or(Phase::Starting, |since| {
            Phase::Working((now - since).max(0))
        });
    }
    match last_turn(data) {
        None => Phase::Starting,
        Some(turn) if turn.status.is_some() => Phase::Stopped,
        Some(turn) => Phase::Finished(turn_duration_ms(
            turn.turn_started_at.as_deref(),
            turn.turn_ended_at.as_deref(),
        )),
    }
}

/// What the window's header shows; the title and the agent only once read.
pub(crate) fn facts(view: &ConversationView) -> Facts {
    let Some(data) = view.data.as_deref() else {
        return Facts {
            phase: Phase::Starting,
            title: None,
            provider: None,
            model: None,
        };
    };
    Facts {
        // The live clock ticks once a step: now, not when it last did.
        phase: phase(data, view.running_since(), time::now_ms()),
        title: view
            .note_source()
            .map(|(.., title)| title)
            .filter(|title| !title.is_empty()),
        provider: data.provider_id.clone(),
        model: data.model.clone(),
    }
}

/// `47 s`, `2 min 10 s`, `1 h 07 min`.
pub(crate) fn span(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    let (hours, minutes, seconds) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours} h {minutes:02} min")
    } else if minutes > 0 {
        format!("{minutes} min {seconds} s")
    } else {
        format!("{seconds} s")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Changes {
    pub files: usize,
    pub additions: usize,
    pub deletions: usize,
}

/// The files the last turn edited, once it settled.
pub(super) fn changes(data: &Conversation) -> Option<Changes> {
    if data.running || data.waiting {
        return None;
    }
    let mut files = HashSet::new();
    let mut found = Changes::default();
    for annotation in &last_turn(data)?.annotations {
        let Annotation::ToolCall(call) = annotation else {
            continue;
        };
        if classify_tool_action(&call.action) != ToolKind::Edit || call.failure.is_some() {
            continue;
        }
        let detail = call.detail.as_ref();
        files.insert(
            detail
                .and_then(|detail| detail.file.clone())
                .or_else(|| call.file.clone())
                .unwrap_or_else(|| call.id.clone()),
        );
        if let Some(stats) = diff_stats(detail.and_then(|detail| detail.diff.as_deref())) {
            found.additions += stats.additions;
            found.deletions += stats.deletions;
        }
    }
    found.files = files.len();
    (found.files > 0).then_some(found)
}
