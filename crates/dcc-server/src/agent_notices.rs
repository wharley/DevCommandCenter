//! What a computer without a window did, or could not do, for its agents'
//! tasks while nobody looked: kept in a file (`agent-notices.json`) and read
//! by the paired computer with the team, which tells the person once.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

const KEEP: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NoticeKind {
    /// The task's pull request was opened.
    Opened,
    /// Its changes went to the pull request it had.
    Pushed,
    /// It could not be sent, and why: it waits for the person.
    NotDelivered { error: String },
    /// It still misses these project rules after being told: it waits.
    RulesMissed { rules: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentNotice {
    /// When, which also tells one from another.
    pub at: String,
    pub task_id: String,
    pub task: String,
    /// The agent's name; empty for a task the person opened.
    pub agent: String,
    #[serde(flatten)]
    pub kind: NoticeKind,
}

fn file(app_data: &Path) -> PathBuf {
    app_data.join("agent-notices.json")
}

/// Oldest first.
pub fn read(app_data: &Path) -> Vec<AgentNotice> {
    std::fs::read_to_string(file(app_data))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn add(app_data: &Path, task: (&str, &str), agent: &str, kind: NoticeKind, now: DateTime<Utc>) {
    let mut list = read(app_data);
    list.push(AgentNotice {
        at: now.to_rfc3339(),
        task_id: task.0.to_string(),
        task: task.1.to_string(),
        agent: agent.to_string(),
        kind,
    });
    let extra = list.len().saturating_sub(KEEP);
    list.drain(..extra);
    crate::json_file::write(&file(app_data), &list);
}

/// Whether what the task's turn that ended at `ended_at` left could not be
/// sent: it is the person's to send.
pub fn delivery_failed(app_data: &Path, task_id: &str, ended_at: &str) -> bool {
    let time = |at: &str| DateTime::parse_from_rfc3339(at).ok();
    let Some(ended) = time(ended_at) else {
        return false;
    };
    read(app_data)
        .iter()
        .rfind(|notice| notice.task_id == task_id)
        .is_some_and(|last| {
            matches!(
                last.kind,
                NoticeKind::NotDelivered { .. } | NoticeKind::RulesMissed { .. }
            ) && time(&last.at).is_some_and(|at| at >= ended)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_delivery_is_the_persons_until_the_task_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let at = |text: &str| {
            DateTime::parse_from_rfc3339(text)
                .unwrap()
                .with_timezone(&Utc)
        };
        let failed = NoticeKind::NotDelivered {
            error: "checks".into(),
        };
        add(
            dir.path(),
            ("w-1", "Frete"),
            "Backend",
            failed.clone(),
            at("2026-12-27T10:05:00Z"),
        );
        assert_eq!(read(dir.path())[0].kind, failed);
        let is_failed = |task: &str, ended: &str| delivery_failed(dir.path(), task, ended);
        assert!(is_failed("w-1", "2026-12-27T10:04:00Z"));
        // A later turn is a new try; another task is its own.
        assert!(!is_failed("w-1", "2026-12-27T10:20:00Z"));
        assert!(!is_failed("w-2", "2026-12-27T10:04:00Z"));
        add(
            dir.path(),
            ("w-1", "Frete"),
            "Backend",
            NoticeKind::Opened,
            at("2026-12-27T10:21:00Z"),
        );
        assert!(!is_failed("w-1", "2026-12-27T10:04:00Z"));
    }
}
