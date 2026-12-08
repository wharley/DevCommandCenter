//! "O turno deixou N erros novos" (B6, slice 6). When a task's turn opens
//! and the editor's server already runs for its checkout, the hub's errors
//! are noted; when it closes, the clean open files are re-read from disk,
//! the servers settle, and the errors that were not there before become
//! the turn's recap. No server is started for this.

use std::collections::HashMap;
use std::sync::Arc;

use dcc_infra::lsp::Severity;
use gpui::{App, AppContext, Context, Entity, Global, Task};

use super::{Problem, fresh_problems, hub};

/// What the turn left broken, in one checkout of the task.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnRecap {
    pub root: String,
    pub new: Vec<Problem>,
    /// Errors from before that are gone.
    pub resolved: usize,
}

/// One task as the rail reads it: its checkout and whether a turn is open.
pub struct TurnState {
    pub task_id: String,
    pub checkout: String,
    pub open: bool,
}

#[derive(Default)]
pub struct TurnChecks {
    /// Open turns: the errors of each checkout with a server at the start
    /// (none ran: nothing to compare).
    open: HashMap<String, Vec<(String, Vec<Problem>)>>,
    recaps: HashMap<String, Arc<TurnRecap>>,
    checking: HashMap<String, Task<()>>,
}

struct ChecksGlobal(Entity<TurnChecks>);
impl Global for ChecksGlobal {}

/// The app's turn checks, made on first use.
pub fn turn_checks(cx: &mut App) -> Entity<TurnChecks> {
    if let Some(global) = cx.try_global::<ChecksGlobal>() {
        return global.0.clone();
    }
    let checks = cx.new(|_| TurnChecks::default());
    cx.set_global(ChecksGlobal(checks.clone()));
    checks
}

/// The errors in `after` that `before` did not have (the same file, code
/// and message; the line may move), and how many of `before`'s are gone.
pub fn compare(before: &[Problem], after: &[Problem]) -> (Vec<Problem>, usize) {
    let key = |problem: &Problem| {
        (
            problem.path.clone(),
            problem.diagnostic.code.clone(),
            problem.diagnostic.message.trim().to_string(),
        )
    };
    let errors = |list: &[Problem]| -> Vec<Problem> {
        list.iter()
            .filter(|problem| problem.diagnostic.severity == Severity::Error)
            .cloned()
            .collect()
    };
    let mut left: HashMap<_, usize> = HashMap::new();
    for problem in errors(before) {
        *left.entry(key(&problem)).or_default() += 1;
    }
    let mut new = Vec::new();
    for problem in errors(after) {
        match left.get_mut(&key(&problem)) {
            Some(count) if *count > 0 => *count -= 1,
            _ => new.push(problem),
        }
    }
    (new, left.values().sum())
}

/// The rail's tasks as turns to watch.
pub fn turns_of(data: &crate::data::loader::SidebarData) -> Vec<TurnState> {
    data.tasks
        .iter()
        .map(|task| TurnState {
            task_id: task.id.clone(),
            checkout: task
                .worktree_path
                .clone()
                .filter(|path| !path.is_empty())
                .unwrap_or_else(|| task.root_path.clone()),
            open: data
                .activities
                .get(&task.id)
                .is_some_and(|activity| activity.is_turn_open()),
        })
        .collect()
}

impl TurnChecks {
    /// The rail's latest read: turns that opened are noted, turns that
    /// closed are checked.
    pub fn observe(&mut self, turns: Vec<TurnState>, cx: &mut Context<Self>) {
        let hub = hub(cx);
        let listed: Vec<String> = turns.iter().map(|turn| turn.task_id.clone()).collect();
        self.open.retain(|task_id, _| listed.contains(task_id));
        for turn in turns {
            match (turn.open, self.open.contains_key(&turn.task_id)) {
                (true, false) => {
                    let before = {
                        let hub = hub.read(cx);
                        hub.roots_at(&turn.checkout)
                            .into_iter()
                            .map(|root| {
                                let problems = hub.problems(&root);
                                (root, problems)
                            })
                            .collect()
                    };
                    self.checking.remove(&turn.task_id);
                    if self.recaps.remove(&turn.task_id).is_some() {
                        cx.notify();
                    }
                    self.open.insert(turn.task_id, before);
                }
                (false, true) => {
                    let before = self.open.remove(&turn.task_id).unwrap_or_default();
                    if !before.is_empty() {
                        self.check(turn.task_id, before, cx);
                    }
                }
                _ => {}
            }
        }
    }

    fn check(
        &mut self,
        task_id: String,
        before: Vec<(String, Vec<Problem>)>,
        cx: &mut Context<Self>,
    ) {
        let hub = hub(cx).downgrade();
        let id = task_id.clone();
        let task = cx.spawn(async move |checks, cx| {
            let mut recap: Option<TurnRecap> = None;
            for (root, before) in before {
                let Some(after) = fresh_problems(hub.clone(), root.clone(), cx).await else {
                    return;
                };
                let (new, resolved) = compare(&before, &after);
                match recap.as_mut() {
                    Some(recap) => {
                        recap.new.extend(new);
                        recap.resolved += resolved;
                    }
                    None => {
                        recap = Some(TurnRecap {
                            root,
                            new,
                            resolved,
                        })
                    }
                }
            }
            let Some(recap) = recap.filter(|recap| !recap.new.is_empty()) else {
                return;
            };
            let _ = checks.update(cx, |checks, cx| {
                checks.recaps.insert(id, Arc::new(recap));
                cx.notify();
            });
        });
        self.checking.insert(task_id, task);
    }

    /// The last turn's recap for the task, while no new turn opened.
    pub fn recap(&self, task_id: &str) -> Option<Arc<TurnRecap>> {
        self.recaps.get(task_id).cloned()
    }

    /// A recap as if a turn had left it (other screens' tests).
    #[cfg(test)]
    pub fn insert_for_tests(&mut self, task_id: &str, recap: TurnRecap, cx: &mut Context<Self>) {
        self.recaps.insert(task_id.to_string(), Arc::new(recap));
        cx.notify();
    }

    /// Its request sent to the composer.
    pub fn dismiss(&mut self, task_id: &str, cx: &mut Context<Self>) {
        if self.recaps.remove(task_id).is_some() {
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "lsp_turns_tests.rs"]
mod tests;
