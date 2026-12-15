//! "Agentes": how many tasks the agents keep running at once (Synara's
//! "parallel tasks", 8 by default, 1–12). Past it a task waits "Na fila" and
//! starts by itself when one ends (`dcc_tauri::agent_task_queue`). Kept with
//! the triggers, which the server reads too.

use gpui::{AnyElement, BorrowAppContext, Context, div, prelude::*, px};

use super::Settings;
use super::general::{card, heading};
use crate::data::agent_triggers::{AgentTriggers, MAX_TASK_LIMIT, MIN_TASK_LIMIT};
use crate::i18n::{Args, Translate};
use crate::ui::ToggleGroup;

/// The numbers offered, the default among them.
pub(crate) const TASK_LIMIT_CHOICES: [usize; 6] = [1, 2, 4, 6, 8, 12];

impl Settings {
    pub(super) fn agents_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let limit = cx
            .try_global::<AgentTriggers>()
            .map_or(dcc_tauri::agent_triggers::task_limit::DEFAULT_TASK_LIMIT, |triggers| {
                triggers.task_limit()
            });
        let entity = cx.entity().downgrade();
        let picked = TASK_LIMIT_CHOICES.iter().position(|choice| *choice == limit);
        let group = ToggleGroup::new(
            "settings-agents-task-limit",
            TASK_LIMIT_CHOICES
                .iter()
                .map(|choice| choice.to_string().into())
                .collect(),
            picked,
        )
        .on_select(move |index, _, cx| {
            let limit = TASK_LIMIT_CHOICES[index].clamp(MIN_TASK_LIMIT, MAX_TASK_LIMIT);
            if cx.has_global::<AgentTriggers>() {
                cx.update_global::<AgentTriggers, _>(|triggers, _| triggers.set_task_limit(limit));
            }
            let _ = entity.update(cx, |_, cx| cx.notify());
        });
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                card(cx)
                    .debug_selector(|| "settings-agents-task-limit-card".into())
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(heading(
                        cx.t("settings.agents.taskLimit.title"),
                        cx.t_with(
                            "settings.agents.taskLimit.body",
                            &Args::default().with("limit", limit.to_string()),
                        ),
                        cx,
                    ))
                    .child(group),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choices_hold_the_default_and_stay_in_bounds() {
        assert!(TASK_LIMIT_CHOICES.contains(&dcc_tauri::agent_triggers::task_limit::DEFAULT_TASK_LIMIT));
        assert!(TASK_LIMIT_CHOICES
            .iter()
            .all(|choice| (MIN_TASK_LIMIT..=MAX_TASK_LIMIT).contains(choice)));
    }
}
