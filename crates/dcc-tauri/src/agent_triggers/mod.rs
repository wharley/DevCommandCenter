//! What wakes a resident agent by itself, as the person set it on the
//! agent's page: every trigger starts off and is turned on per agent, and
//! the runs it starts have a ceiling — `DAILY_RUNS` a day for the agent and
//! `TARGET_RUNS` a day for one pull request or task — so a busy day does not
//! turn into an open tab of paid runs. Kept in `agent-triggers.json` in the
//! app's data folder, with the runs of the last two weeks. Here, beside the
//! sessions, so the server that runs the agents owns it too (with no screen,
//! `docs/PLANO_MAQUINA_SEM_TELA`); the native app wraps it.

pub mod auto_send;
pub mod brake;
pub mod ceiling;
pub mod change;
pub mod grants;
pub mod grants_check;
pub mod quiet;
pub mod task_limit;
pub mod turns;

pub use auto_send::{AutoSend, ReviewSend, MAX_DELIVER_NOTE};
pub use brake::UNATTENDED_LIMIT;
pub use ceiling::CEILING_CHOICES;
pub use change::TriggerChange;
pub use grants::apply_grants;
pub use quiet::{QuietHours, QUIET_CHOICES};

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Runs a day for one agent, every trigger together.
pub const DAILY_RUNS: usize = 5;
/// Runs a day for one pull request or task.
pub const TARGET_RUNS: usize = 2;
/// Runs older than this are forgotten: two weeks, as the bulletin compares
/// the last week with the one before.
const KEEP_DAYS: i64 = 14;

/// What wakes an agent and each time it did, shared with the phone's room
/// (`dcc_core::domain::agent_trigger`).
pub use dcc_core::domain::agent_trigger::{Trigger, TriggerRun as Run};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Stored {
    /// The triggers turned on, by agent.
    on: BTreeMap<String, Vec<Trigger>>,
    #[serde(deserialize_with = "known_runs")]
    runs: Vec<Run>,
    /// The failing commit each pull request was last looked at for, by
    /// `<agent>|<url>`: one failure wakes the agent once, a new push again.
    failures: BTreeMap<String, String>,
    /// The latest review activity seen on each pull request, by
    /// `<agent>|<url>`: only what comes after it wakes the agent.
    received: BTreeMap<String, String>,
    /// When each agent's "review received" was turned on: a pull request
    /// seen for the first time with activity after it is news (its first
    /// review is what puts it on the list), before it only where it starts.
    received_since: BTreeMap<String, String>,
    /// Each agent's ceiling a day when the person picked one; 0 is none
    /// (`agent_ceiling`).
    pub(crate) ceilings: BTreeMap<String, usize>,
    /// "Pausar todos": no trigger wakes anyone.
    pub(crate) paused: bool,
    /// The hours no trigger wakes anyone (`agent_quiet`).
    pub(crate) quiet: Option<quiet::QuietHours>,
    /// When the person last talked to each agent (`agent_brake`).
    pub(crate) attended: BTreeMap<String, String>,
    /// What each agent may send without asking (`agent_auto_send`).
    pub(crate) auto_send: BTreeMap<String, auto_send::AutoSend>,
    /// The tasks agents may run at once, once the person picked it
    /// (`task_limit`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) task_limit: Option<usize>,
    /// The repositories another computer's Reviewer took over, by
    /// `<agent>|<trigger>` (`turns`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) handed_over: BTreeMap<String, std::collections::BTreeSet<String>>,
}

/// The runs this version knows: one of a trigger that is gone (a source's,
/// before they left) is dropped, not the whole file with the switches.
fn known_runs<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<Vec<Run>, D::Error> {
    let runs = Vec::<serde_json::Value>::deserialize(reader)?;
    Ok(runs
        .into_iter()
        .filter_map(|run| serde_json::from_value(run).ok())
        .collect())
}

/// One copy of the file in memory. The file is what counts: the server and
/// the app (and a second process) each keep a copy, so every change locks
/// the file, reads it again when someone else wrote it since, changes it and
/// writes it whole (a temporary file and a rename), and a reader catches up
/// with `refresh`. A copy never writes over what another one wrote.
#[derive(Default)]
pub struct AgentTriggers {
    path: Option<PathBuf>,
    pub(crate) stored: Stored,
    /// The file as this copy last read or wrote it.
    seen: Option<Stamp>,
}

/// When a file was last written, and its size: enough to tell that another
/// copy wrote it.
type Stamp = (std::time::SystemTime, u64);

fn stamp(path: &std::path::Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// Why a trigger does not run now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Off,
    /// "Pausar todos".
    Paused,
    /// Inside the quiet hours.
    Quiet,
    /// Too many runs in a row without the person (`agent_brake`).
    Unattended,
    DailyLimit,
    TargetLimit,
}

fn local_day(at: &str) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|time| time.with_timezone(&Local).date_naive())
}

impl AgentTriggers {
    pub fn load(path: PathBuf) -> Self {
        let mut triggers = Self {
            path: Some(path),
            ..Self::default()
        };
        triggers.refresh();
        triggers
    }

    /// Reads the file again when another copy wrote it since; true when it
    /// did. Cheap when nothing changed (one `stat`).
    pub fn refresh(&mut self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        let now = stamp(path);
        if now.is_some() && now == self.seen {
            return false;
        }
        let read = std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let changed = match read {
            Some(stored) => {
                let changed = stored != self.stored;
                self.stored = stored;
                changed
            }
            // Missing: nothing kept yet. Unreadable: keep what this copy has
            // rather than forget every switch.
            None => false,
        };
        self.seen = now;
        changed
    }

    /// Before a change: holds the file's lock until the returned handle
    /// drops (the end of the change), with this copy caught up.
    pub(crate) fn begin(&mut self) -> Option<std::fs::File> {
        let path = self.path.clone()?;
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))
            .ok()?;
        let locked = lock.lock().is_ok();
        self.refresh();
        locked.then_some(lock)
    }

    pub(crate) fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(raw) = serde_json::to_string(&self.stored) else {
            return;
        };
        let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let written =
            std::fs::write(&temporary, raw).and_then(|()| std::fs::rename(&temporary, &path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        self.seen = stamp(&path);
    }

    pub fn is_on(&self, agent_id: &str, trigger: Trigger) -> bool {
        self.stored
            .on
            .get(agent_id)
            .is_some_and(|on| on.contains(&trigger))
    }

    /// Whether the agent has any trigger on (its mascot keeps an eye open).
    pub fn any_on(&self, agent_id: &str) -> bool {
        self.stored
            .on
            .get(agent_id)
            .is_some_and(|on| !on.is_empty())
    }

    pub fn set(&mut self, agent_id: &str, trigger: Trigger, on: bool) {
        let _lock = self.begin();
        let triggers = self.stored.on.entry(agent_id.to_string()).or_default();
        triggers.retain(|candidate| *candidate != trigger);
        if on {
            triggers.push(trigger);
            triggers.sort();
        }
        if triggers.is_empty() {
            self.stored.on.remove(agent_id);
        }
        // Turned on again: what came while it was off is not news.
        if on && trigger == Trigger::ReviewReceived {
            let prefix = format!("{agent_id}|");
            self.stored
                .received
                .retain(|key, _| !key.starts_with(&prefix));
            self.stored
                .received_since
                .insert(agent_id.to_string(), Utc::now().to_rfc3339());
        }
        self.save();
    }

    /// The agent's runs today, in the person's day.
    pub fn runs_today(&self, agent_id: &str, now: DateTime<Utc>) -> usize {
        let today = now.with_timezone(&Local).date_naive();
        self.stored
            .runs
            .iter()
            .filter(|run| run.agent_id == agent_id && local_day(&run.at) == Some(today))
            .filter(|run| !matches!(run.trigger, Trigger::Routine | Trigger::Watch))
            .count()
    }

    /// Whether `trigger` may wake the agent for `target` now.
    pub fn check(
        &self,
        agent_id: &str,
        trigger: Trigger,
        target: &str,
        now: DateTime<Utc>,
    ) -> Result<(), Held> {
        if !self.is_on(agent_id, trigger) {
            return Err(Held::Off);
        }
        self.quiet_check(now)?;
        self.brake_check(agent_id)?;
        if self.at_ceiling(agent_id, now) {
            return Err(Held::DailyLimit);
        }
        let today = now.with_timezone(&Local).date_naive();
        let for_target = self
            .stored
            .runs
            .iter()
            .filter(|run| {
                run.agent_id == agent_id
                    && run.target == target
                    && local_day(&run.at) == Some(today)
            })
            .count();
        if for_target >= TARGET_RUNS {
            return Err(Held::TargetLimit);
        }
        Ok(())
    }

    /// The checks failing on `sha` were not looked at yet for this agent.
    pub fn is_new_failure(&self, agent_id: &str, url: &str, sha: &str) -> bool {
        self.stored
            .failures
            .get(&format!("{agent_id}|{url}"))
            .is_none_or(|seen| seen != sha)
    }

    /// A review activity seen on `url`: true when it came after the one
    /// seen before. A pull request seen for the first time is news when its
    /// activity came after the trigger was turned on (its first review is
    /// what lists it); older reviews never wake the agent.
    /// The latest review activity already seen on that pull request.
    pub fn received_at(&self, agent_id: &str, url: &str) -> Option<String> {
        self.stored
            .received
            .get(&format!("{agent_id}|{url}"))
            .cloned()
    }

    pub fn advance_received(&mut self, agent_id: &str, url: &str, latest: &str) -> bool {
        let _lock = self.begin();
        let key = format!("{agent_id}|{url}");
        // Turned on before this was kept: from now on.
        if !self.stored.received_since.contains_key(agent_id) {
            self.stored
                .received_since
                .insert(agent_id.to_string(), Utc::now().to_rfc3339());
            self.save();
        }
        let after = |earlier: &str| match (
            DateTime::parse_from_rfc3339(latest),
            DateTime::parse_from_rfc3339(earlier),
        ) {
            (Ok(latest), Ok(earlier)) => latest > earlier,
            _ => false,
        };
        let news = match self.stored.received.get(&key) {
            None => self
                .stored
                .received_since
                .get(agent_id)
                .is_some_and(|since| after(since)),
            Some(seen) => after(seen),
        };
        if news || !self.stored.received.contains_key(&key) {
            self.stored.received.insert(key, latest.to_string());
            self.save();
        }
        news
    }

    /// The failure on `sha` is handled (looked at, or held by a ceiling).
    pub fn mark_failure(&mut self, agent_id: &str, url: &str, sha: &str) {
        let _lock = self.begin();
        self.stored
            .failures
            .insert(format!("{agent_id}|{url}"), sha.to_string());
        self.save();
    }

    /// Pull requests no longer failing are forgotten, so failing again later
    /// is news.
    pub fn keep_failures(&mut self, agent_id: &str, failing: &[&str]) {
        let _lock = self.begin();
        let before = self.stored.failures.len();
        self.stored.failures.retain(|key, _| {
            key.split_once('|')
                .is_none_or(|(agent, url)| agent != agent_id || failing.contains(&url))
        });
        if self.stored.failures.len() != before {
            self.save();
        }
    }

    /// The runs of the last week, oldest first.
    pub fn runs(&self) -> &[Run] {
        &self.stored.runs
    }

    /// A run started; runs older than a week go.
    pub fn record(&mut self, agent_id: &str, trigger: Trigger, target: &str, now: DateTime<Utc>) {
        let _lock = self.begin();
        let cutoff = now - Duration::days(KEEP_DAYS);
        self.stored.runs.retain(|run| {
            DateTime::parse_from_rfc3339(&run.at).is_ok_and(|at| at.with_timezone(&Utc) > cutoff)
        });
        self.stored.runs.push(Run {
            agent_id: agent_id.to_string(),
            trigger,
            target: target.to_string(),
            at: now.to_rfc3339(),
        });
        self.save();
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_pull_requests_first_review_after_the_trigger_wakes_the_agent() {
        let dir = tempfile::tempdir().unwrap();
        let mut triggers = AgentTriggers::load(dir.path().join("agent-triggers.json"));
        triggers.set("rev", Trigger::ReviewReceived, true);
        let soon = (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339();
        let long_ago = "2026-01-01T10:00:00Z";
        // Listed for the first time by its first review, after turning on.
        assert!(triggers.advance_received("rev", "pr/1032", &soon));
        // Seen again with nothing newer: no news.
        assert!(!triggers.advance_received("rev", "pr/1032", &soon));
        // Another pull request whose review came before turning on: only
        // where it starts.
        assert!(!triggers.advance_received("rev", "pr/1021", long_ago));
    }

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_trigger_is_off_until_turned_on_and_runs_stop_at_the_ceilings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-triggers.json");
        let mut triggers = AgentTriggers::load(path.clone());
        let now = at("2026-11-06T15:00:00Z");
        let check = |triggers: &AgentTriggers, target: &str, now| {
            triggers.check("rev", Trigger::PrUpdated, target, now)
        };
        assert_eq!(check(&triggers, "pr-1", now), Err(Held::Off));
        assert!(!triggers.any_on("rev"));

        triggers.set("rev", Trigger::PrUpdated, true);
        assert!(triggers.any_on("rev"));
        assert_eq!(check(&triggers, "pr-1", now), Ok(()));
        for _ in 0..TARGET_RUNS {
            triggers.record("rev", Trigger::PrUpdated, "pr-1", now);
        }
        assert_eq!(check(&triggers, "pr-1", now), Err(Held::TargetLimit));
        for index in TARGET_RUNS..DAILY_RUNS {
            triggers.record("rev", Trigger::PrUpdated, &format!("pr-{index}"), now);
        }
        assert_eq!(check(&triggers, "pr-new", now), Err(Held::DailyLimit));
        // Another agent has its own ceiling.
        triggers.set("other", Trigger::PrUpdated, true);
        assert_eq!(
            triggers.check("other", Trigger::PrUpdated, "pr-1", now),
            Ok(())
        );

        // The next day starts over; the setting and the runs are kept.
        let tomorrow = now + Duration::days(1);
        let again = AgentTriggers::load(path.clone());
        assert!(again.is_on("rev", Trigger::PrUpdated));
        assert_eq!(again.runs_today("rev", now), DAILY_RUNS);
        assert_eq!(
            again.check("rev", Trigger::PrUpdated, "pr-1", tomorrow),
            Ok(())
        );

        // Two weeks later the old runs are gone.
        let mut later = again;
        later.record("rev", Trigger::PrUpdated, "pr-9", now + Duration::days(15));
        assert_eq!(later.stored.runs.len(), 1);

        // A failure is news once per commit, and again after it recovers.
        assert!(later.is_new_failure("rev", "pr-1", "abc"));
        later.mark_failure("rev", "pr-1", "abc");
        assert!(!later.is_new_failure("rev", "pr-1", "abc"));
        assert!(later.is_new_failure("rev", "pr-1", "def"), "a new push");
        assert!(later.is_new_failure("other", "pr-1", "abc"), "per agent");
        later.keep_failures("rev", &["pr-2"]);
        assert!(later.is_new_failure("rev", "pr-1", "abc"), "it recovered");

        // Reviews: the first sight is where it starts; only later ones wake.
        assert!(!later.advance_received("rev", "pr-1", "2026-11-06T10:00:00Z"));
        assert!(!later.advance_received("rev", "pr-1", "2026-11-06T10:00:00Z"));
        assert!(later.advance_received("rev", "pr-1", "2026-11-06T11:00:00Z"));
        assert!(!later.advance_received("rev", "pr-1", "2026-11-06T11:00:00Z"));
        // Turned on again: it starts over, so the time off is not news.
        later.set("rev", Trigger::ReviewReceived, true);
        assert!(!later.advance_received("rev", "pr-1", "2026-11-06T12:00:00Z"));
        later.set("rev", Trigger::ReviewReceived, false);

        later.set("rev", Trigger::PrUpdated, false);
        assert!(!AgentTriggers::load(path).any_on("rev"));
    }

    #[test]
    fn a_run_of_a_trigger_that_left_does_not_lose_the_switches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-triggers.json");
        std::fs::write(
            &path,
            r#"{"on":{"rev":["reviewRequested"]},"runs":[
                {"agentId":"sup","trigger":"source","target":"slack","at":"2026-12-09T10:00:00Z"},
                {"agentId":"rev","trigger":"ciFailed","target":"w-1","at":"2026-12-09T11:00:00Z"}
            ]}"#,
        )
        .unwrap();
        let read = AgentTriggers::load(path);
        assert!(read.is_on("rev", Trigger::ReviewRequested));
        assert_eq!(read.runs().len(), 1);
        assert_eq!(read.runs()[0].trigger, Trigger::CiFailed);
    }

    #[test]
    fn two_copies_of_the_file_never_write_over_each_other() {
        use super::quiet::QuietHours;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-triggers.json");
        // The app's copy and the server's, both read before either writes.
        let mut app = AgentTriggers::load(path.clone());
        let mut server = AgentTriggers::load(path.clone());
        app.set("dev", Trigger::ReviewRequested, true);
        server.set_paused(true);
        server.record("dev", Trigger::Routine, "r-1", chrono::Utc::now());
        app.set_quiet(Some(QuietHours { from: 22, to: 8 }));
        let read = AgentTriggers::load(path);
        assert!(read.is_on("dev", Trigger::ReviewRequested));
        assert!(read.paused());
        assert_eq!(read.runs().len(), 1);
        assert_eq!(read.quiet(), Some(QuietHours { from: 22, to: 8 }));
        // A reader catches up without writing.
        assert!(server.refresh());
        assert_eq!(server.quiet(), Some(QuietHours { from: 22, to: 8 }));
        assert!(!server.refresh(), "nothing new");
    }

    #[test]
    fn an_unreadable_file_keeps_what_the_copy_has() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent-triggers.json");
        let mut copy = AgentTriggers::load(path.clone());
        copy.set("dev", Trigger::ReviewRequested, true);
        std::fs::write(&path, "{ half a fi").unwrap();
        assert!(!copy.refresh());
        assert!(copy.is_on("dev", Trigger::ReviewRequested));
    }
}
