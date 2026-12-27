//! The project rules' check when a task's turn ends, with no model
//! (`dcc_core::domain::project_rules_check`): a turn that changed what a rule
//! watches without what it requires ("the code without its tests") goes back
//! to the same agent, in the same conversation, with a `[DCC]` message. Once
//! per turn of the person's: when the turn DCC asked for still misses, the
//! person is told and nothing is sent again. While a task is checked, or
//! misses a rule, its automatic delivery waits (`deliver_auto`).
//!
//! No clock of its own: the tasks are looked at when the sidebar's rows
//! change. Only turns that ended after the app started count.

use std::collections::{HashMap, HashSet};

use dcc_core::domain::project_rules_check::{RuleMiss, miss_prompt, unmet_in};
use gpui::Context;

use super::Shell;
use crate::data::desktop_api::{DesktopApi, TurnOptions};
use crate::data::machine_care::works_alone;
use crate::data::task_git;
use crate::data::task_place::TaskPlace;
use crate::i18n::{Args, Translate};
use crate::screens::sidebar::turn_ends::EndedTurn;
use crate::ui::Toaster;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Checking,
    /// The agent was told; its next turn is the one DCC asked for.
    SentBack,
    /// Still missing after that: the person decides.
    Told,
}

pub(super) struct RulesWatch {
    started_ms: i64,
    /// Each turn end looked at, once.
    seen: HashSet<String>,
    phases: HashMap<String, Phase>,
}

impl Default for RulesWatch {
    fn default() -> Self {
        Self {
            started_ms: chrono::Utc::now().timestamp_millis(),
            seen: HashSet::new(),
            phases: HashMap::new(),
        }
    }
}

impl RulesWatch {
    /// Whether the task's delivery waits: checked now, or missing a rule.
    pub(super) fn holds(&self, task_id: &str) -> bool {
        self.phases.contains_key(task_id)
    }
}

/// What the check found.
enum Outcome {
    Met,
    Missed(Vec<RuleMiss>),
}

/// The rules the turn missed. Blocking; off the UI thread. What starts a
/// check is what the turn changed (everything not committed, when its
/// capture is not there, or when this is the turn DCC asked for); what
/// meets it may be anywhere not committed.
fn check(api: Option<&DesktopApi>, turn: &EndedTurn, sent_back: bool) -> Outcome {
    // Read where the task lives: this Mac, or its machine.
    let Some(place) = TaskPlace::of(&turn.root, Some(&turn.task_id)) else {
        return Outcome::Met;
    };
    let Some((rules, present)) = task_git::rules_inputs(&place, &turn.project_root) else {
        return Outcome::Met;
    };
    if !rules.iter().any(|rule| rule.has_check()) {
        return Outcome::Met;
    }
    let touched = if sent_back {
        present.clone()
    } else {
        api.and_then(|api| {
            api.last_turn_review(&turn.session_id, &turn.task_id, None)
                .ok()
                .flatten()
        })
        .map(|review| review.files.into_iter().map(|file| file.path).collect())
        .unwrap_or_else(|| present.clone())
    };
    let misses = unmet_in(&rules, &touched, &present);
    if misses.is_empty() {
        Outcome::Met
    } else {
        Outcome::Missed(misses)
    }
}

fn titles(misses: &[RuleMiss]) -> String {
    misses
        .iter()
        .map(|miss| format!("\"{}\"", miss.title))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Shell {
    /// The sidebar's rows changed: each turn that just ended is checked.
    pub(super) fn rules_due(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let ended: Vec<EndedTurn> = self
            .sidebar
            .read(cx)
            .ended_turns()
            .into_iter()
            .filter(|turn| turn.ended_ms >= self.rules.started_ms)
            // That machine checks its own, with this app closed too.
            .filter(|turn| {
                TaskPlace::machine_of(&turn.root).is_none_or(|machine| !works_alone(&machine, cx))
            })
            .filter(|turn| {
                let key = format!("{}:{}:{}", turn.task_id, turn.session_id, turn.ended_at);
                self.rules.seen.insert(key)
            })
            .collect();
        for turn in ended {
            let previous = self
                .rules
                .phases
                .insert(turn.task_id.clone(), Phase::Checking);
            let sent_back = previous == Some(Phase::SentBack);
            // The server that runs the task: its turn review, and the
            // `[DCC]` message back.
            let api = match TaskPlace::of(&turn.root, Some(&turn.task_id)) {
                Some(place) if !place.is_local() => place.machine_api(),
                _ => DesktopApi::load(),
            };
            cx.spawn(async move |shell, cx| {
                let (outcome, turn, api) = cx
                    .background_executor()
                    .spawn(async move {
                        let outcome = check(api.as_ref(), &turn, sent_back);
                        (outcome, turn, api)
                    })
                    .await;
                let _ = shell.update(cx, |shell, cx| {
                    shell.rules_checked(outcome, turn, api, sent_back, cx)
                });
            })
            .detach();
        }
    }

    fn rules_checked(
        &mut self,
        outcome: Outcome,
        turn: EndedTurn,
        api: Option<DesktopApi>,
        sent_back: bool,
        cx: &mut Context<Self>,
    ) {
        let misses = match outcome {
            Outcome::Met => {
                self.rules.phases.remove(&turn.task_id);
                // What waited for the check may go now.
                self.deliver_due(cx);
                return;
            }
            Outcome::Missed(misses) => misses,
        };
        let args = Args::default()
            .with("task", turn.task_name.clone())
            .with("rules", titles(&misses));
        if sent_back {
            self.rules.phases.insert(turn.task_id.clone(), Phase::Told);
            let title = cx.t_with("skills.rules.notice.still", &args).to_string();
            let body = cx.t("skills.rules.notice.stillBody").to_string();
            crate::ui::attention::notify_away(&title, &body);
            Toaster::warning(format!("{title}. {body}"), cx);
            return;
        }
        let Some(api) = api else {
            self.rules.phases.insert(turn.task_id.clone(), Phase::Told);
            return;
        };
        self.rules
            .phases
            .insert(turn.task_id.clone(), Phase::SentBack);
        let prompt = miss_prompt(&misses);
        let session = turn.session_id.clone();
        cx.spawn(async move |shell, cx| {
            let sent = cx
                .background_executor()
                .spawn(
                    async move { api.send_turn(&session, &prompt, None, &TurnOptions::default()) },
                )
                .await;
            let _ = shell.update(cx, |shell, cx| {
                let key = if sent.is_ok() {
                    "skills.rules.notice.sent"
                } else {
                    shell.rules.phases.insert(turn.task_id.clone(), Phase::Told);
                    "skills.rules.notice.failed"
                };
                Toaster::info(cx.t_with(key, &args), cx);
            });
        })
        .detach();
    }
}
