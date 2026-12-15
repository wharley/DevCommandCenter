//! The person's answers to the pull request cards under a task of the
//! team's conversation ("Abrir PR?", "Fazer merge?"), in `pr-asks.json`
//! beside the app's other files, so a card asks once per task (and a merge
//! once per pull request) across restarts and on both screens: the desktop
//! and the phone (through the server, in the same process) share one copy.
//! "Perguntar de novo" takes the "Agora não" back and lets the card ask
//! past its hour. Answers older than two weeks go on load.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const FILE: &str = "pr-asks.json";
const KEEP_DAYS: i64 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    NotNow,
    /// "Agora": the pull request opened (or the push went to it).
    Opened,
    /// "Sim, fazer merge": GitHub took the merge.
    Merged,
    /// "Perguntar de novo" after "Agora não".
    AskAgain,
}

impl Answer {
    pub fn key(self) -> &'static str {
        match self {
            Answer::NotNow => "notNow",
            Answer::Opened => "opened",
            Answer::Merged => "merged",
            Answer::AskAgain => "askAgain",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [
            Answer::NotNow,
            Answer::Opened,
            Answer::Merged,
            Answer::AskAgain,
        ]
        .into_iter()
        .find(|answer| answer.key() == key)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answered {
    pub task_id: String,
    /// The pull request a merge answer is about; none for "Abrir PR".
    #[serde(default)]
    pub number: Option<u32>,
    pub answer: Answer,
    pub at: DateTime<Utc>,
    /// The task's branch when it was answered: a completed task's worktree
    /// is no longer read, and its card still names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PrAsks {
    #[serde(default)]
    answers: Vec<Answered>,
}

impl PrAsks {
    /// The answers stored at `path`, the old ones left out.
    pub fn load(path: &Path) -> Self {
        let mut asks: Self = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let since = Utc::now() - chrono::Duration::days(KEEP_DAYS);
        asks.answers.retain(|answered| answered.at > since);
        asks
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = fs::write(path, bytes);
        }
    }

    /// The answer about opening the task's pull request, or about merging
    /// pull request `number`.
    pub fn answer(&self, task_id: &str, number: Option<u32>) -> Option<&Answered> {
        self.answers
            .iter()
            .rev()
            .find(|answered| answered.task_id == task_id && answered.number == number)
    }

    /// Every answer about the task.
    pub fn of_task<'a>(&'a self, task_id: &'a str) -> impl Iterator<Item = &'a Answered> + 'a {
        self.answers
            .iter()
            .filter(move |answered| answered.task_id == task_id)
    }

    pub fn put(
        &mut self,
        task_id: &str,
        number: Option<u32>,
        answer: Answer,
        branch: Option<String>,
    ) {
        self.answers
            .retain(|answered| !(answered.task_id == task_id && answered.number == number));
        self.answers.push(Answered {
            task_id: task_id.to_string(),
            number,
            answer,
            at: Utc::now(),
            branch: branch.filter(|branch| !branch.trim().is_empty()),
        });
    }

    /// The branch named by any answer about the task, the latest first.
    pub fn branch(&self, task_id: &str) -> Option<&str> {
        self.answers
            .iter()
            .rev()
            .filter(|answered| answered.task_id == task_id)
            .find_map(|answered| answered.branch.as_deref())
    }

    /// The person asked again: its card may ask past the hour.
    pub fn asked_again(&self, task_id: &str) -> bool {
        self.answers
            .iter()
            .any(|answered| answered.task_id == task_id && answered.answer == Answer::AskAgain)
    }
}

type Shared = Mutex<Option<(PathBuf, PrAsks)>>;

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(Default::default)
}

/// Reads the process's answers at `path` (loaded once).
pub fn read<R>(path: &Path, f: impl FnOnce(&PrAsks) -> R) -> R {
    let mut held = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if held.as_ref().is_none_or(|(at, _)| at != path) {
        *held = Some((path.to_path_buf(), PrAsks::load(path)));
    }
    f(&held.as_ref().expect("loaded").1)
}

/// Records an answer in the process's copy and on disk.
pub fn put(
    path: &Path,
    task_id: &str,
    number: Option<u32>,
    answer: Answer,
    branch: Option<String>,
) {
    let mut held = shared()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if held.as_ref().is_none_or(|(at, _)| at != path) {
        *held = Some((path.to_path_buf(), PrAsks::load(path)));
    }
    let asks = &mut held.as_mut().expect("loaded").1;
    asks.put(task_id, number, answer, branch);
    asks.save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_kept_per_question_and_old_ones_go() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        put(&path, "t1", None, Answer::NotNow, Some("dcc/cupom".into()));
        put(&path, "t1", Some(214), Answer::Merged, None);
        // Both screens read the one copy; the file says the same.
        assert_eq!(
            read(&path, |asks| asks.answer("t1", None).map(|a| a.answer)),
            Some(Answer::NotNow)
        );
        let read_back = PrAsks::load(&path);
        assert_eq!(
            read_back.answer("t1", Some(214)).unwrap().answer,
            Answer::Merged
        );
        assert!(read_back.answer("t1", Some(215)).is_none());
        put(&path, "t1", None, Answer::AskAgain, None);
        assert!(read(&path, |asks| asks.asked_again("t1")));
        assert_eq!(read(&path, |asks| asks.of_task("t1").count()), 2);
        // "Perguntar de novo" named none: the branch an older answer kept holds.
        assert_eq!(
            read(&path, |asks| asks.branch("t1").map(str::to_string)),
            None,
            "the ship answer was replaced"
        );
        put(&path, "t1", None, Answer::Opened, Some("dcc/cupom".into()));
        assert_eq!(PrAsks::load(&path).branch("t1"), Some("dcc/cupom"));
        // Two weeks on, the answers are history.
        let mut old = PrAsks::load(&path);
        for answered in &mut old.answers {
            answered.at -= chrono::Duration::days(KEEP_DAYS + 1);
        }
        old.save(&path);
        assert!(PrAsks::load(&path).answer("t1", None).is_none());
        assert_eq!(Answer::from_key("askAgain"), Some(Answer::AskAgain));
    }
}
