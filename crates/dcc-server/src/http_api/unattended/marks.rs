//! What this computer already handled for its agents, in a small file
//! (`unattended.json`): written before each thing is acted on, so a restart
//! in the middle neither loses nor repeats it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use dcc_tauri::commands::pr_hub_since::PullRequestHubReviewed;
use serde::{Deserialize, Serialize};

/// Deliveries remembered as tried.
const KEPT_TRIES: usize = 300;

/// Where the project's rules stand on a task's last turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Phase {
    Met,
    /// The agent was told; its next turn is the one DCC asked for.
    SentBack,
    /// Still missing after that: the person decides.
    Told,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RuleMark {
    /// `<session>:<when its turn ended>`
    pub turn: String,
    pub phase: Phase,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    /// When this computer started working alone: a turn that ended before
    /// it is old news.
    since: String,
    /// The latest activity told of each reviewed pull request, by URL.
    announced: BTreeMap<String, String>,
    /// A search was read before: the first one announces nothing old.
    searched: bool,
    /// By task id.
    rules: BTreeMap<String, RuleMark>,
    /// `task_delivery::changes_key`, oldest first.
    tried: Vec<String>,
    /// The task of each of the person's open pull requests, by URL: once
    /// it merges the task may be completed and its branch gone.
    pull_requests: BTreeMap<String, String>,
}

pub(super) struct Marks {
    path: PathBuf,
    stored: Stored,
}

fn at(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

impl Marks {
    pub fn load(app_data: &Path) -> Self {
        let path = app_data.join("unattended.json");
        let stored: Stored = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let mut marks = Self { path, stored };
        if marks.stored.since.is_empty() {
            marks.stored.since = Utc::now().to_rfc3339();
            marks.save();
        }
        marks
    }

    fn save(&self) {
        crate::json_file::write(&self.path, &self.stored);
    }

    /// Whether a turn that ended at `ended_at` is from before this started.
    pub fn is_old(&self, ended_at: &str) -> bool {
        match (at(ended_at), at(&self.stored.since)) {
            (Some(ended), Some(since)) => ended < since,
            _ => true,
        }
    }

    /// The reviewed pull requests with commits or replies not told yet;
    /// none from the very first search. The ones no longer listed (merged,
    /// closed) are forgotten.
    pub fn news(&mut self, reviewed: &[PullRequestHubReviewed]) -> Vec<PullRequestHubReviewed> {
        let announced = &mut self.stored.announced;
        announced.retain(|url, _| reviewed.iter().any(|pr| &pr.url == url));
        let mut news = Vec::new();
        for pr in reviewed {
            let since = &pr.since;
            let Some(last) = since
                .last_activity
                .as_deref()
                .filter(|_| since.commits + since.replies > 0)
            else {
                continue;
            };
            let told = announced
                .get(&pr.url)
                .is_some_and(|told| at(last) <= at(told));
            if !told {
                announced.insert(pr.url.clone(), last.to_string());
                news.push(pr.clone());
            }
        }
        if !std::mem::replace(&mut self.stored.searched, true) {
            news.clear();
        }
        self.save();
        news
    }

    pub fn rule(&self, task: &str) -> Option<&RuleMark> {
        self.stored.rules.get(task)
    }

    pub fn set_rule(&mut self, task: &str, turn: &str, phase: Phase) {
        let mark = RuleMark {
            turn: turn.to_string(),
            phase,
        };
        self.stored.rules.insert(task.to_string(), mark);
        self.save();
    }

    /// Only the tasks there still are.
    pub fn keep_rules(&mut self, there: impl Fn(&str) -> bool) {
        let before = self.stored.rules.len();
        self.stored.rules.retain(|task, _| there(task));
        if self.stored.rules.len() != before {
            self.save();
        }
    }

    pub fn was_tried(&self, key: &str) -> bool {
        self.stored.tried.iter().any(|tried| tried == key)
    }

    pub fn try_once(&mut self, key: &str) {
        self.stored.tried.push(key.to_string());
        let extra = self.stored.tried.len().saturating_sub(KEPT_TRIES);
        self.stored.tried.drain(..extra);
        self.save();
    }

    /// The task of the pull request at `url`, as it was while open.
    pub fn task_of(&self, url: &str) -> Option<&str> {
        self.stored.pull_requests.get(url).map(String::as_str)
    }

    /// The person's open pull requests with a task now; one that settled is
    /// kept while the search still lists it.
    pub fn follow(&mut self, open: BTreeMap<String, String>, listed: impl Fn(&str) -> bool) {
        let mut followed = std::mem::take(&mut self.stored.pull_requests);
        followed.retain(|url, _| listed(url));
        followed.extend(open);
        self.stored.pull_requests = followed;
        self.save();
    }
}
