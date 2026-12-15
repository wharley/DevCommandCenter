//! The person's answers to the pull request cards (`pr_ask`): the app's
//! handle on `dcc_tauri::pr_asks`, the one copy the phone's answers (through
//! the server) go to as well, in `pr-asks.json`. Tests keep theirs in
//! memory.

use std::path::{Path, PathBuf};

use gpui::{App, Global};

pub use dcc_tauri::pr_asks::{Answer, Answered};

#[derive(Default)]
pub struct PrAsks {
    path: Option<PathBuf>,
    memory: dcc_tauri::pr_asks::PrAsks,
}

impl Global for PrAsks {}

impl PrAsks {
    pub fn init(cx: &mut App) {
        cx.set_global(Self::load(Some(&crate::prefs::native_file(
            dcc_tauri::pr_asks::FILE,
        ))));
    }

    /// The shared answers at `path`; none: kept in memory (tests).
    pub fn load(path: Option<&Path>) -> Self {
        Self {
            path: path.map(Path::to_path_buf),
            memory: Default::default(),
        }
    }

    /// The answer about opening the task's pull request, or about merging
    /// pull request `number`.
    pub fn answer(&self, task_id: &str, number: Option<u32>) -> Option<Answered> {
        match &self.path {
            Some(path) => {
                dcc_tauri::pr_asks::read(path, |asks| asks.answer(task_id, number).cloned())
            }
            None => self.memory.answer(task_id, number).cloned(),
        }
    }

    pub fn put(
        &mut self,
        task_id: &str,
        number: Option<u32>,
        answer: Answer,
        branch: Option<String>,
    ) {
        match &self.path {
            Some(path) => dcc_tauri::pr_asks::put(path, task_id, number, answer, branch),
            None => self.memory.put(task_id, number, answer, branch),
        }
    }

    /// The branch an answer about the task kept.
    pub fn branch(&self, task_id: &str) -> Option<String> {
        match &self.path {
            Some(path) => {
                dcc_tauri::pr_asks::read(path, |asks| asks.branch(task_id).map(str::to_string))
            }
            None => self.memory.branch(task_id).map(str::to_string),
        }
    }
}

/// The global, or none before the app set it (tests that do not).
pub fn asks(cx: &App) -> Option<&PrAsks> {
    cx.try_global::<PrAsks>()
}
