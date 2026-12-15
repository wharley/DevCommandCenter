//! Watches an agent asks for in its conversation (Synara's gated
//! heartbeats): "keep an eye on PR #12's checks", "tell me when main moves",
//! "watch this page". DCC checks the target itself, with no model and no
//! command the agent wrote, and wakes the agent's conversation only when the
//! value changed, telling it what changed (before → after). The first check
//! only records where it starts; a check that fails never wakes; at most
//! `WAKES_PER_DAY` wakes a local day, and a change past that comes whole in
//! the next one. "Look again in 20 minutes" is a check-back: one wake at a
//! time, which waits up to an hour while the conversation is busy.
//!
//! The pure rules; the checks and the storage live in the desktop.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Local, Utc};
use serde::{Deserialize, Serialize};

/// The most wakes a watch gets a local day.
pub const WAKES_PER_DAY: u32 = 4;
/// The most watches an agent keeps at once.
pub const MAX_WATCHES_PER_AGENT: usize = 8;
/// How often a watch is checked, in minutes, when the agent says nothing.
pub const DEFAULT_EVERY_MINUTES: u32 = 5;
pub const MIN_EVERY_MINUTES: u32 = 5;
pub const MAX_EVERY_MINUTES: u32 = 24 * 60;
/// How long a check-back waits for a busy conversation before it is dropped.
pub const CHECK_BACK_GRACE_MINUTES: i64 = 60;
pub const MAX_CHECK_BACK_MINUTES: u32 = 7 * 24 * 60;
pub const MAX_URL_CHARS: usize = 2_000;
pub const MAX_NOTE_CHARS: usize = 600;

/// What a watch looks at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum WatchTarget {
    /// A pull request's state, its checks and whether it merges, in a
    /// repository of one of the agent's projects ("owner/name").
    PrChecks { repository: String, number: u64 },
    /// A branch's head commit, local, or on a remote of the project.
    BranchHead {
        #[serde(default, rename = "projectId")]
        project_id: String,
        branch: String,
        #[serde(default)]
        remote: Option<String>,
    },
    /// A public https page's status and a hash of its body.
    Url { url: String },
    /// No target: wake once, at `at` ("olho de novo em 20 min").
    CheckBack { at: String },
}

/// What one check saw, field by field ("checks" → "failing (lint)").
pub type WatchValue = BTreeMap<String, String>;

/// One check: the value, or why it could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Observation {
    Seen(WatchValue),
    Failed(String),
}

/// A change the watch saw.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchChange {
    pub from: WatchValue,
    pub to: WatchValue,
    pub at: String,
    /// It woke the agent; false when the day's wakes were spent.
    pub woke: bool,
}

/// Where a watch stands between checks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WatchState {
    /// What the agent last heard of (or the starting point).
    pub value: Option<WatchValue>,
    pub checked_at: Option<String>,
    pub last_change: Option<WatchChange>,
    /// The local day the wakes count against ("YYYY-MM-DD").
    pub wake_day: String,
    pub wakes_on_day: u32,
    pub consecutive_errors: u32,
    pub last_error: Option<String>,
}

/// A watch as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentWatch {
    pub id: String,
    pub agent_id: String,
    /// The conversation it wakes: the agent's own, where it was asked.
    pub session_id: String,
    pub target: WatchTarget,
    /// What the agent wants to do when it changes, in its words.
    #[serde(default)]
    pub note: String,
    pub every_minutes: u32,
    pub created_at: String,
    #[serde(default)]
    pub state: WatchState,
}

/// The day a wake counts against, in the person's local time.
pub fn local_day(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%Y-%m-%d").to_string()
}

/// Why the target cannot be watched; none when it can.
pub fn target_error(target: &WatchTarget, now: DateTime<Utc>) -> Option<String> {
    match target {
        WatchTarget::PrChecks { repository, number } => {
            let parts: Vec<&str> = repository.split('/').collect();
            let valid = parts.len() == 2 && parts.iter().all(|part| !part.trim().is_empty());
            if !valid {
                return Some("repository must be owner/name, as GitHub shows it".to_string());
            }
            (*number == 0).then(|| "number must be the pull request's number".to_string())
        }
        WatchTarget::BranchHead {
            project_id, branch, ..
        } => {
            if project_id.trim().is_empty() {
                return Some("projectId must name one of your projects".to_string());
            }
            let bad = branch.trim().is_empty()
                || branch.starts_with('-')
                || branch.contains("..")
                || branch.chars().any(|c| c.is_whitespace() || c == '~' || c == '^' || c == ':');
            bad.then(|| "branch must be a branch name, like main or feature/cupom".to_string())
        }
        WatchTarget::Url { url } => {
            if url.chars().count() > MAX_URL_CHARS {
                return Some("the url is too long".to_string());
            }
            let Some(rest) = url.strip_prefix("https://") else {
                return Some("the url must start with https://".to_string());
            };
            let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
            if host.is_empty() {
                return Some("the url has no host".to_string());
            }
            host.contains('@')
                .then(|| "the url cannot carry a user or password".to_string())
        }
        WatchTarget::CheckBack { at } => {
            let Some(at) = parse(at) else {
                return Some("the check-back time is not valid".to_string());
            };
            if at > now + Duration::minutes(MAX_CHECK_BACK_MINUTES as i64) {
                return Some("a check-back is at most a week away".to_string());
            }
            None
        }
    }
}

fn parse(at: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// Whether two watches are the same request: a repeat reuses the first.
pub fn same_target(a: &WatchTarget, b: &WatchTarget) -> bool {
    match (a, b) {
        (
            WatchTarget::PrChecks { repository: r1, number: n1 },
            WatchTarget::PrChecks { repository: r2, number: n2 },
        ) => r1.eq_ignore_ascii_case(r2) && n1 == n2,
        (WatchTarget::CheckBack { .. }, WatchTarget::CheckBack { .. }) => false,
        _ => a == b,
    }
}

/// Whether the watch is due for a check at `now`.
pub fn due(watch: &AgentWatch, now: DateTime<Utc>) -> bool {
    if let WatchTarget::CheckBack { at } = &watch.target {
        return parse(at).is_some_and(|at| at <= now);
    }
    match watch.state.checked_at.as_deref().and_then(parse) {
        None => true,
        Some(last) => now - last >= Duration::minutes(watch.every_minutes.max(MIN_EVERY_MINUTES) as i64),
    }
}

/// A check-back too late to still be told: the conversation stayed busy
/// past the grace.
pub fn check_back_expired(watch: &AgentWatch, now: DateTime<Utc>) -> bool {
    match &watch.target {
        WatchTarget::CheckBack { at } => parse(at)
            .is_some_and(|at| now - at > Duration::minutes(CHECK_BACK_GRACE_MINUTES)),
        _ => false,
    }
}

/// One check's verdict: whether it wakes the agent, and the new state. The
/// first value is the starting point and never wakes. A value that differs
/// from the one the agent last heard of wakes it and becomes that value;
/// with the day's wakes spent, the change is noted but the value stays, so
/// the next wake tells the whole change. A failed check never wakes.
pub fn decide(state: &WatchState, observation: Observation, now: DateTime<Utc>) -> (bool, WatchState) {
    let day = local_day(now);
    let wakes_today = if state.wake_day == day { state.wakes_on_day } else { 0 };
    let base = WatchState {
        value: state.value.clone(),
        checked_at: Some(now.to_rfc3339()),
        last_change: state.last_change.clone(),
        wake_day: day,
        wakes_on_day: wakes_today,
        consecutive_errors: 0,
        last_error: None,
    };
    let value = match observation {
        Observation::Failed(error) => {
            return (
                false,
                WatchState {
                    consecutive_errors: state.consecutive_errors + 1,
                    last_error: Some(error.chars().take(500).collect()),
                    ..base
                },
            );
        }
        Observation::Seen(value) => value,
    };
    let Some(recorded) = state.value.clone() else {
        return (
            false,
            WatchState {
                value: Some(value),
                ..base
            },
        );
    };
    if recorded == value {
        return (false, base);
    }
    let change = WatchChange {
        from: recorded,
        to: value.clone(),
        at: now.to_rfc3339(),
        woke: false,
    };
    if wakes_today >= WAKES_PER_DAY {
        return (
            false,
            WatchState {
                last_change: Some(change),
                ..base
            },
        );
    }
    (
        true,
        WatchState {
            value: Some(value),
            last_change: Some(WatchChange { woke: true, ..change }),
            wakes_on_day: wakes_today + 1,
            ..base
        },
    )
}

/// The target in a few words ("PR acme/app#12").
pub fn describe(target: &WatchTarget) -> String {
    match target {
        WatchTarget::PrChecks { repository, number } => format!("PR {repository}#{number}"),
        WatchTarget::BranchHead { branch, remote, .. } => match remote {
            Some(remote) => format!("branch {remote}/{branch}"),
            None => format!("branch {branch}"),
        },
        WatchTarget::Url { url } => url.clone(),
        WatchTarget::CheckBack { at } => format!("check-back at {at}"),
    }
}

/// "checks: pending → failing (lint); merge: clean": what changed first,
/// then the rest as it is.
pub fn describe_change(from: &WatchValue, to: &WatchValue) -> String {
    let mut keys: Vec<&String> = from.keys().chain(to.keys()).collect();
    keys.sort();
    keys.dedup();
    let none = "none".to_string();
    let changed = keys
        .iter()
        .filter(|key| from.get(**key) != to.get(**key))
        .map(|key| format!("{key}: {} → {}", from.get(*key).unwrap_or(&none), to.get(*key).unwrap_or(&none)));
    let same = keys
        .iter()
        .filter(|key| from.get(**key) == to.get(**key))
        .map(|key| format!("{key}: {}", to.get(*key).unwrap_or(&none)));
    changed.chain(same).collect::<Vec<_>>().join("; ")
}

/// How a wake's turn starts: the room shows it as a line of its own, not as
/// the person's words.
pub const WATCH_MARK: &str = "[DCC] Watch: ";
pub const CHECK_BACK_MARK: &str = "[DCC] Check-back: ";

/// Only what changed ("checks: pending → failing (lint)").
pub fn changed_only(from: &WatchValue, to: &WatchValue) -> String {
    let mut keys: Vec<&String> = from.keys().chain(to.keys()).collect();
    keys.sort();
    keys.dedup();
    let none = "none".to_string();
    keys.iter()
        .filter(|key| from.get(**key) != to.get(**key))
        .map(|key| format!("{key}: {} → {}", from.get(*key).unwrap_or(&none), to.get(*key).unwrap_or(&none)))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The turn a wake sends to the agent's conversation. Its first line is
/// what the room shows.
pub fn wake_prompt(watch: &AgentWatch) -> String {
    let note = if watch.note.trim().is_empty() {
        String::new()
    } else {
        format!("\n\nWhat you said you would do: {}", watch.note.trim())
    };
    match (&watch.target, &watch.state.last_change) {
        (WatchTarget::CheckBack { .. }, _) => {
            let first = watch.note.lines().next().unwrap_or("").trim();
            format!(
                "{CHECK_BACK_MARK}{}\n\nThe time you asked to look again has come (watch {}).{note}\n\nLook now and tell the person where it stands in two or three lines.",
                if first.is_empty() { "look again" } else { first },
                watch.id
            )
        }
        (target, Some(change)) => format!(
            "{WATCH_MARK}{} — {}\n\nDCC checked it (watch {}) and it changed at {}: {}. DCC keeps the new value; you do not need to.{note}\n\nTell the person what changed and what it means for them in two or three lines; act only on what they already asked.",
            describe(target),
            changed_only(&change.from, &change.to),
            watch.id,
            change.at,
            describe_change(&change.from, &change.to)
        ),
        (target, None) => format!("{WATCH_MARK}{}{note}", describe(target)),
    }
}

/// The room's line for a wake's turn: watch (true) or check-back (false),
/// and its first line after the mark.
pub fn watch_line(text: &str) -> Option<(bool, &str)> {
    if let Some(rest) = text.strip_prefix(WATCH_MARK) {
        return Some((true, rest.lines().next().unwrap_or("").trim()));
    }
    text.strip_prefix(CHECK_BACK_MARK)
        .map(|rest| (false, rest.lines().next().unwrap_or("").trim()))
}

/// The value a pull request gives: its state, its checks in a word (with
/// the failing names) and whether it merges.
pub fn pr_value(state: &str, draft: bool, checks: &str, merge: &str) -> WatchValue {
    let open = state.eq_ignore_ascii_case("open");
    WatchValue::from([
        (
            "pr".to_string(),
            if draft && open { "draft".to_string() } else { state.to_lowercase() },
        ),
        ("checks".to_string(), checks.chars().take(200).collect()),
        (
            "merge".to_string(),
            if open { merge.to_lowercase() } else { "n/a".to_string() },
        ),
    ])
}

/// "failing (lint, test)", "pending", "passing" or "none", from each
/// check's name and conclusion (empty while it runs).
pub fn checks_word(checks: &[(String, String)]) -> String {
    if checks.is_empty() {
        return "none".to_string();
    }
    let mut failing: Vec<&str> = checks
        .iter()
        .filter(|(_, conclusion)| {
            matches!(
                conclusion.to_ascii_lowercase().as_str(),
                "failure" | "cancelled" | "timed_out" | "action_required" | "startup_failure" | "error"
            )
        })
        .map(|(name, _)| name.as_str())
        .collect();
    if !failing.is_empty() {
        failing.sort();
        failing.dedup();
        return format!("failing ({})", failing.join(", "));
    }
    if checks.iter().any(|(_, conclusion)| conclusion.is_empty()) {
        return "pending".to_string();
    }
    "passing".to_string()
}

pub fn head_value(sha: &str) -> WatchValue {
    WatchValue::from([("head".to_string(), sha.chars().take(12).collect())])
}

pub fn url_value(status: u16, body_hash: &str) -> WatchValue {
    WatchValue::from([
        ("status".to_string(), status.to_string()),
        ("body".to_string(), body_hash.chars().take(16).collect()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    fn seen(checks: &str) -> Observation {
        Observation::Seen(pr_value("OPEN", false, checks, "CLEAN"))
    }

    #[test]
    fn the_first_check_is_the_start_and_only_a_change_wakes() {
        let now = at("2026-12-15T15:00:00Z");
        let (wake, state) = decide(&WatchState::default(), seen("pending"), now);
        assert!(!wake, "the first check only records where it starts");
        let (wake, state) = decide(&state, seen("pending"), now + Duration::minutes(5));
        assert!(!wake);
        let (wake, state) = decide(&state, seen("failing (lint)"), now + Duration::minutes(10));
        assert!(wake);
        let change = state.last_change.clone().unwrap();
        assert_eq!(
            describe_change(&change.from, &change.to),
            "checks: pending → failing (lint); merge: clean; pr: open"
        );
        let watch = AgentWatch {
            id: "w".into(),
            agent_id: "a".into(),
            session_id: "s".into(),
            target: WatchTarget::PrChecks { repository: "acme/app".into(), number: 12 },
            note: String::new(),
            every_minutes: 5,
            created_at: String::new(),
            state: state.clone(),
        };
        assert_eq!(
            watch_line(&wake_prompt(&watch)),
            Some((true, "PR acme/app#12 — checks: pending → failing (lint)"))
        );
        // A failed check never wakes, and keeps what was seen.
        let (wake, failed) = decide(&state, Observation::Failed("gh: rate limit".into()), now + Duration::minutes(15));
        assert!(!wake);
        assert_eq!(failed.value, state.value);
        assert_eq!(failed.consecutive_errors, 1);
    }

    #[test]
    fn past_four_wakes_a_change_waits_and_comes_whole() {
        let mut now = at("2026-12-15T15:00:00Z");
        let (_, mut state) = decide(&WatchState::default(), seen("a"), now);
        for round in 0..WAKES_PER_DAY {
            now += Duration::minutes(5);
            let (wake, next) = decide(&state, seen(&format!("v{round}")), now);
            assert!(wake);
            state = next;
        }
        now += Duration::minutes(5);
        let (wake, held) = decide(&state, seen("pending"), now);
        assert!(!wake, "the day's wakes are spent");
        assert_eq!(held.value, state.value, "the agent still holds what it last heard");
        assert!(!held.last_change.as_ref().unwrap().woke);
        // The next day, the whole change since then.
        let (wake, next) = decide(&held, seen("passing"), now + Duration::days(1));
        assert!(wake);
        let change = next.last_change.unwrap();
        assert_eq!(change.from["checks"], format!("v{}", WAKES_PER_DAY - 1));
        assert_eq!(change.to["checks"], "passing");
    }

    #[test]
    fn targets_are_checked_before_they_are_kept() {
        let now = at("2026-12-15T15:00:00Z");
        let pr = |repository: &str, number| WatchTarget::PrChecks { repository: repository.into(), number };
        assert!(target_error(&pr("acme/app", 12), now).is_none());
        assert!(target_error(&pr("acme", 12), now).is_some());
        assert!(target_error(&pr("acme/app", 0), now).is_some());
        let url = |url: &str| WatchTarget::Url { url: url.into() };
        assert!(target_error(&url("https://status.acme.com/api"), now).is_none());
        assert!(target_error(&url("http://acme.com"), now).is_some());
        assert!(target_error(&url("https://user:pw@acme.com"), now).is_some());
        let branch = |branch: &str| WatchTarget::BranchHead {
            project_id: "p".into(),
            branch: branch.into(),
            remote: None,
        };
        assert!(target_error(&branch("feature/cupom"), now).is_none());
        assert!(target_error(&branch("--upload-pack=x"), now).is_some());
        assert!(target_error(&branch("a..b"), now).is_some());
        let back = |minutes| WatchTarget::CheckBack {
            at: (now + Duration::minutes(minutes)).to_rfc3339(),
        };
        assert!(target_error(&back(20), now).is_none());
        assert!(target_error(&back(60 * 24 * 8), now).is_some());
        // A repeat of the same request is the same watch.
        assert!(same_target(&pr("Acme/App", 12), &pr("acme/app", 12)));
        assert!(!same_target(&pr("acme/app", 12), &pr("acme/app", 13)));
    }

    #[test]
    fn a_watch_is_due_by_its_interval_and_a_check_back_by_its_time() {
        let now = at("2026-12-15T15:00:00Z");
        let mut watch = AgentWatch {
            id: "w1".into(),
            agent_id: "a".into(),
            session_id: "s".into(),
            target: WatchTarget::Url { url: "https://acme.com".into() },
            note: "avisar a pessoa".into(),
            every_minutes: 10,
            created_at: now.to_rfc3339(),
            state: WatchState::default(),
        };
        assert!(due(&watch, now), "never checked");
        watch.state.checked_at = Some(now.to_rfc3339());
        assert!(!due(&watch, now + Duration::minutes(9)));
        assert!(due(&watch, now + Duration::minutes(10)));
        watch.target = WatchTarget::CheckBack {
            at: (now + Duration::minutes(20)).to_rfc3339(),
        };
        assert!(!due(&watch, now + Duration::minutes(19)));
        assert!(due(&watch, now + Duration::minutes(20)));
        assert!(!check_back_expired(&watch, now + Duration::minutes(79)));
        assert!(check_back_expired(&watch, now + Duration::minutes(81)));
        let prompt = wake_prompt(&watch);
        assert_eq!(watch_line(&prompt), Some((false, "avisar a pessoa")));
        assert!(prompt.contains("What you said you would do: avisar a pessoa"));
    }

    #[test]
    fn checks_read_in_one_word() {
        let check = |name: &str, conclusion: &str| (name.to_string(), conclusion.to_string());
        assert_eq!(checks_word(&[]), "none");
        assert_eq!(checks_word(&[check("lint", "SUCCESS"), check("test", "")]), "pending");
        assert_eq!(checks_word(&[check("lint", "SUCCESS")]), "passing");
        assert_eq!(
            checks_word(&[check("test", "FAILURE"), check("lint", "FAILURE"), check("e2e", "")]),
            "failing (lint, test)"
        );
        let closed = pr_value("MERGED", false, "passing", "CLEAN");
        assert_eq!(closed["merge"], "n/a");
        assert_eq!(pr_value("OPEN", true, "none", "BLOCKED")["pr"], "draft");
    }
}
