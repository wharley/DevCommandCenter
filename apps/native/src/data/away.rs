//! "Enquanto você esteve fora" (Compozy's): what each agent did since the
//! person last looked, as a strip of beats — nothing new, told something,
//! needed the person, went wrong — with the counts under it. Read from
//! what the team's conversation already has (its lines and its inbox),
//! with no model and nothing new stored but the moment last seen, kept in
//! the native app's own `away-seen.json`. With no moment yet, the last day.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::room_inbox::CardKind;

/// The beats one agent's strip shows, the newest last.
pub const MAX_BEATS: usize = 12;

/// One thing an agent did while the person was away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Beat {
    /// It looked and had nothing to say (a quiet routine).
    Quiet,
    /// It finished something or said something.
    Told,
    /// It waited on the person.
    Need,
    /// Something it did failed.
    Error,
}

/// What a line of an agent's conversation counts as.
pub fn beat_of_line(text: &str) -> Beat {
    if dcc_core::domain::agent_routine::is_quiet(text) {
        Beat::Quiet
    } else {
        Beat::Told
    }
}

/// What an inbox card counts as; none while it still runs.
pub fn beat_of_card(kind: &CardKind) -> Option<Beat> {
    match kind {
        CardKind::TaskResult { .. } => Some(Beat::Told),
        CardKind::TaskWaiting { .. } => Some(Beat::Need),
        CardKind::PrReview { running: true, .. } => None,
        CardKind::PrReview { failed: true, .. } => Some(Beat::Error),
        CardKind::PrReview { .. } => Some(Beat::Told),
    }
}

/// One agent's strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentBeats {
    pub agent_id: String,
    pub beats: Vec<Beat>,
}

/// How many of each, over the whole time away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub quiet: usize,
    pub told: usize,
    pub need: usize,
    pub error: usize,
}

impl Counts {
    fn add(&mut self, beat: Beat) {
        match beat {
            Beat::Quiet => self.quiet += 1,
            Beat::Told => self.told += 1,
            Beat::Need => self.need += 1,
            Beat::Error => self.error += 1,
        }
    }

    pub fn total(&self) -> usize {
        self.quiet + self.told + self.need + self.error
    }
}

fn parse(at: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// Whether a card belongs to the time away: still unread, or come after
/// the last look (opening one reads it, and it stays until "Marcar como
/// visto").
pub fn fresh(unread: bool, at: &str, since: &str) -> bool {
    unread || matches!((parse(at), parse(since)), (Some(at), Some(since)) if at > since)
}

/// The strips of the agents in `order` that did anything after `since`,
/// from `happened` (agent, when, beat) in any order.
pub fn strips(
    happened: impl IntoIterator<Item = (String, String, Beat)>,
    since: &str,
    order: &[String],
) -> (Vec<AgentBeats>, Counts) {
    let since = parse(since);
    let mut after: Vec<(DateTime<Utc>, String, Beat)> = happened
        .into_iter()
        .filter_map(|(agent, at, beat)| {
            let at = parse(&at)?;
            since
                .is_none_or(|since| at > since)
                .then_some((at, agent, beat))
        })
        .collect();
    after.sort_by_key(|(at, _, _)| *at);
    let mut counts = Counts::default();
    for (_, _, beat) in &after {
        counts.add(*beat);
    }
    let strips = order
        .iter()
        .filter_map(|agent_id| {
            let beats: Vec<Beat> = after
                .iter()
                .filter(|(_, agent, _)| agent == agent_id)
                .map(|(_, _, beat)| *beat)
                .collect();
            if beats.is_empty() {
                return None;
            }
            let skip = beats.len().saturating_sub(MAX_BEATS);
            Some(AgentBeats {
                agent_id: agent_id.clone(),
                beats: beats[skip..].to_vec(),
            })
        })
        .collect();
    (strips, counts)
}

/// When the person last looked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AwaySeen {
    pub seen_at: String,
    #[serde(skip)]
    path: Option<PathBuf>,
}

fn iso(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl AwaySeen {
    /// The stored moment; the last day when there is none. `path` none:
    /// kept in memory (tests).
    pub fn load(path: Option<&Path>, now: DateTime<Utc>) -> Self {
        let stored: Option<Self> = path
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let mut seen = stored.unwrap_or_else(|| Self {
            seen_at: iso(now - Duration::days(1)),
            path: None,
        });
        seen.path = path.map(Path::to_path_buf);
        seen
    }

    /// "Marcar como visto": everything until `now`.
    pub fn mark(&mut self, now: DateTime<Utc>) {
        self.seen_at = iso(now);
        if let Some(path) = &self.path {
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            if let Ok(bytes) = serde_json::to_vec_pretty(self) {
                let _ = fs::write(path, bytes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: u32) -> String {
        format!("2026-12-11T10:{minute:02}:00Z")
    }

    #[test]
    fn each_agent_gets_its_beats_since_the_last_look() {
        let order = vec!["coord".to_string(), "qa".to_string(), "docs".to_string()];
        let happened = vec![
            ("qa".to_string(), at(5), Beat::Need),
            ("coord".to_string(), at(1), Beat::Told),
            ("coord".to_string(), at(0), Beat::Quiet),
            ("qa".to_string(), at(2), Beat::Quiet),
            ("coord".to_string(), at(3), Beat::Error),
        ];
        let (strips, counts) = strips(happened, &at(0), &order);
        assert_eq!(
            strips,
            vec![
                AgentBeats {
                    agent_id: "coord".into(),
                    beats: vec![Beat::Told, Beat::Error],
                },
                AgentBeats {
                    agent_id: "qa".into(),
                    beats: vec![Beat::Quiet, Beat::Need],
                },
            ],
            "the look itself and before it count no more; docs did nothing"
        );
        assert_eq!(
            counts,
            Counts {
                quiet: 1,
                told: 1,
                need: 1,
                error: 1
            }
        );
    }

    #[test]
    fn a_card_read_while_away_stays_until_the_next_look() {
        assert!(fresh(true, &at(0), &at(5)), "unread from before");
        assert!(fresh(false, &at(6), &at(5)), "opened, but since the look");
        assert!(!fresh(false, &at(4), &at(5)));
    }

    #[test]
    fn a_strip_keeps_the_newest_beats() {
        let order = vec!["dev".to_string()];
        let happened = (0..20).map(|minute| ("dev".to_string(), at(minute + 1), Beat::Told));
        let (strips, counts) = strips(happened, &at(0), &order);
        assert_eq!(strips[0].beats.len(), MAX_BEATS);
        assert_eq!(counts.told, 20);
    }

    #[test]
    fn with_no_look_yet_the_last_day_counts_and_a_look_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("away-seen.json");
        let now = parse("2026-12-11T10:00:00Z").unwrap();
        let seen = AwaySeen::load(Some(&path), now);
        assert_eq!(seen.seen_at, "2026-12-10T10:00:00.000Z");
        let mut seen = seen;
        seen.mark(now);
        assert_eq!(
            AwaySeen::load(Some(&path), now).seen_at,
            "2026-12-11T10:00:00.000Z"
        );
    }
}
