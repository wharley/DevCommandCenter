//! When DCC asks Anthropic for a Claude account's usage, and what it shows
//! when it does not ask.
//!
//! `api.anthropic.com/api/oauth/usage` answers every app signed in with the
//! same token: Claude Code, the Claude app and DCC share one budget there. Asked
//! too often it answers 429 with a long `retry-after` (an hour, seen on
//! 2026-12-15), and every ask during that time keeps the account refused. So
//! DCC asks at most once per `FRESH` for a sign-in it already has numbers for,
//! asks nothing until a `retry-after` is over, and keeps the last numbers it
//! saw, from that endpoint or from the rate-limit events of Claude's own turns,
//! on disk so they still show after the app restarts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dcc_core::domain::provider::ProviderAccountUsage;

/// How long an answer stands before DCC asks again.
pub(crate) const FRESH: Duration = Duration::from_secs(120);
/// The wait after a 429 that names none.
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(crate) struct UsageGate {
    entries: Mutex<HashMap<String, Entry>>,
}

#[derive(Clone, Copy, Default)]
struct Entry {
    asked_at: Option<Instant>,
    blocked_until: Option<Instant>,
}

impl UsageGate {
    /// Whether to ask Anthropic now for `key`: never while its `retry-after`
    /// runs, and not again within `FRESH` when there are numbers to show.
    pub(crate) fn may_ask(&self, key: &str, has_numbers: bool, now: Instant) -> bool {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(entry) = entries.get(key) else {
            return true;
        };
        if entry.blocked_until.is_some_and(|until| now < until) {
            return false;
        }
        !(has_numbers
            && entry
                .asked_at
                .is_some_and(|asked| now.duration_since(asked) < FRESH))
    }

    pub(crate) fn asked(&self, key: &str, now: Instant) {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries.entry(key.to_string()).or_default();
        entry.asked_at = Some(now);
        entry.blocked_until = None;
    }

    /// Anthropic answered 429: nothing more until its `retry-after` is over.
    pub(crate) fn refused(&self, key: &str, retry_after: Option<Duration>, now: Instant) {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries.entry(key.to_string()).or_default();
        entry.blocked_until = Some(now + retry_after.unwrap_or(DEFAULT_RETRY_AFTER));
    }
}

/// `retry-after` in seconds, the form Anthropic sends.
pub(crate) fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

/// `~/.dcc/claude-usage.json`: the last numbers per sign-in.
pub(crate) fn default_store_path() -> Option<PathBuf> {
    // Tests never write the person's own numbers.
    if cfg!(test) {
        return None;
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".dcc").join("claude-usage.json"))
}

pub(crate) fn load_saved(path: &Path, key: &str) -> Option<ProviderAccountUsage> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut saved: HashMap<String, ProviderAccountUsage> = serde_json::from_str(&raw).ok()?;
    saved.remove(key)
}

/// Best effort: numbers not saved are read again on the next ask.
pub(crate) fn save(path: &Path, key: &str, usage: &ProviderAccountUsage) {
    let mut saved: HashMap<String, ProviderAccountUsage> = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    saved.insert(key.to_string(), usage.clone());
    let Ok(raw) = serde_json::to_string(&saved) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let staged = path.with_extension("json.tmp");
    if std::fs::write(&staged, raw).is_ok() {
        let _ = std::fs::rename(&staged, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::provider::{ProviderAccountUsageState, ProviderId};

    fn usage(percent: f64) -> ProviderAccountUsage {
        ProviderAccountUsage {
            provider_id: ProviderId("claude_code".into()),
            state: ProviderAccountUsageState::Available,
            windows: vec![dcc_core::domain::provider::ProviderUsageWindow {
                id: "five_hour".into(),
                used_percent: percent,
                remaining_percent: 100.0 - percent,
                resets_at: None,
                window_duration_minutes: Some(300),
                is_exhausted: false,
            }],
            reset_credits: None,
            plan_type: None,
            extras: Vec::new(),
            updated_at: "2026-12-15T15:00:00Z".into(),
            is_cached: false,
        }
    }

    #[test]
    fn a_refusal_stops_every_ask_until_its_retry_after() {
        let gate = UsageGate::default();
        let start = Instant::now();
        assert!(gate.may_ask("a", false, start));
        gate.asked("a", start);
        gate.refused("a", Some(Duration::from_secs(3600)), start);
        // Not even without numbers, or the account stays refused.
        assert!(!gate.may_ask("a", false, start + Duration::from_secs(1800)));
        assert!(gate.may_ask("a", false, start + Duration::from_secs(3601)));
        // Another sign-in is its own.
        assert!(gate.may_ask("b", false, start));
    }

    #[test]
    fn numbers_stand_for_a_while_but_a_missing_answer_is_asked_for() {
        let gate = UsageGate::default();
        let start = Instant::now();
        gate.asked("a", start);
        assert!(!gate.may_ask("a", true, start + Duration::from_secs(30)));
        assert!(gate.may_ask("a", false, start + Duration::from_secs(30)));
        assert!(gate.may_ask("a", true, start + FRESH));
    }

    #[test]
    fn a_429_without_retry_after_still_waits() {
        let gate = UsageGate::default();
        let start = Instant::now();
        gate.refused("a", None, start);
        assert!(!gate.may_ask("a", false, start + Duration::from_secs(60)));
    }

    #[test]
    fn retry_after_reads_seconds() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::RETRY_AFTER, "3600".parse().unwrap());
        assert_eq!(retry_after(&headers), Some(Duration::from_secs(3600)));
        headers.insert(reqwest::header::RETRY_AFTER, "soon".parse().unwrap());
        assert_eq!(retry_after(&headers), None);
    }

    #[test]
    fn saved_numbers_survive_per_sign_in() {
        let path = std::env::temp_dir()
            .join(format!("dcc-claude-usage-{}", std::process::id()))
            .join("claude-usage.json");
        save(&path, "personal", &usage(10.0));
        save(&path, "work", &usage(70.0));
        save(&path, "personal", &usage(20.0));
        let personal = load_saved(&path, "personal").unwrap();
        assert_eq!(personal.windows[0].used_percent, 20.0);
        assert_eq!(
            load_saved(&path, "work").unwrap().windows[0].used_percent,
            70.0
        );
        assert!(load_saved(&path, "other").is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
