//! The person's answers to the pull request cards (`pr_ask`), kept in the
//! native app's `pr-asks.json` so a card asks once per task (and a merge
//! once per pull request) across restarts. "Perguntar de novo" takes the
//! "Agora não" back and lets the card ask past its hour. Answers older
//! than two weeks go on load.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use gpui::{App, Global};
use serde::{Deserialize, Serialize};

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answered {
    pub task_id: String,
    /// The pull request a merge answer is about; none for "Abrir PR".
    #[serde(default)]
    pub number: Option<u32>,
    pub answer: Answer,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PrAsks {
    #[serde(default)]
    answers: Vec<Answered>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Global for PrAsks {}

impl PrAsks {
    pub fn init(cx: &mut App) {
        cx.set_global(Self::load(Some(&crate::prefs::native_file("pr-asks.json"))));
    }

    /// The stored answers; `path` none: kept in memory (tests).
    pub fn load(path: Option<&Path>) -> Self {
        let mut asks: Self = path
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let since = Utc::now() - chrono::Duration::days(KEEP_DAYS);
        asks.answers.retain(|answered| answered.at > since);
        asks.path = path.map(Path::to_path_buf);
        asks
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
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

    pub fn put(&mut self, task_id: &str, number: Option<u32>, answer: Answer) {
        self.answers
            .retain(|answered| !(answered.task_id == task_id && answered.number == number));
        self.answers.push(Answered {
            task_id: task_id.to_string(),
            number,
            answer,
            at: Utc::now(),
        });
        self.save();
    }

    /// The person asked again: its card may ask past the hour.
    pub fn asked_again(&self, task_id: &str) -> bool {
        self.answers
            .iter()
            .any(|answered| answered.task_id == task_id && answered.answer == Answer::AskAgain)
    }
}

/// The global, or none before the app set it (tests that do not).
pub fn asks(cx: &App) -> Option<&PrAsks> {
    cx.try_global::<PrAsks>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_kept_per_question_and_old_ones_go() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pr-asks.json");
        let mut asks = PrAsks::load(Some(&path));
        asks.put("t1", None, Answer::NotNow);
        asks.put("t1", Some(214), Answer::Merged);
        let read = PrAsks::load(Some(&path));
        assert_eq!(read.answer("t1", None).unwrap().answer, Answer::NotNow);
        assert_eq!(read.answer("t1", Some(214)).unwrap().answer, Answer::Merged);
        assert!(read.answer("t1", Some(215)).is_none());
        let mut again = read;
        again.put("t1", None, Answer::AskAgain);
        assert!(again.asked_again("t1"));
        // Two weeks on, the answers are history.
        let mut old = PrAsks::load(Some(&path));
        for answered in &mut old.answers {
            answered.at -= chrono::Duration::days(KEEP_DAYS + 1);
        }
        old.save();
        assert!(PrAsks::load(Some(&path)).answer("t1", None).is_none());
    }
}
