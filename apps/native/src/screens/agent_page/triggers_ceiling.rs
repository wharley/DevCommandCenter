//! "Teto por dia" under the agent's triggers (`data::agent_ceiling`): how
//! many times a day triggers may wake it — 5 (the default), 10, 20 or no
//! ceiling. The person's messages, routines and sources never count.

use dcc_tauri::agent_triggers::TriggerChange;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::AgentPage;
use crate::data::agent_triggers::CEILING_CHOICES;
use crate::data::machine_care::{change_triggers, triggers_of};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::ToggleGroup;

impl AgentPage {
    pub(super) fn ceiling_row(&self, agent_id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let current = {
            let (triggers, id) = triggers_of(agent_id, cx)?;
            triggers.daily_ceiling(id)
        };
        let colors = cx.theme().colors.clone();
        let labels: Vec<SharedString> = CEILING_CHOICES
            .iter()
            .map(|choice| match choice {
                Some(count) => count.to_string().into(),
                None => cx.t("agents.triggers.ceiling.none"),
            })
            .collect();
        let picked = CEILING_CHOICES.iter().position(|choice| *choice == current);
        let page = cx.entity().downgrade();
        let (agent, api) = (agent_id.to_string(), self.api.clone());
        let group = ToggleGroup::new("agent-triggers-ceiling", labels, picked).on_select(
            move |index, _, cx| {
                let change = TriggerChange::Ceiling {
                    daily: CEILING_CHOICES[index],
                };
                change_triggers(&agent, change, api.clone(), cx);
                let _ = page.update(cx, |_, cx| cx.notify());
            },
        );
        Some(
            div()
                .debug_selector(|| "agent-triggers-ceiling".into())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("agents.triggers.ceiling.title"))
                .child(group)
                .into_any_element(),
        )
    }
}
