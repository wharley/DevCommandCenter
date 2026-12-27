//! "Gatilhos" on an agent's page: what wakes it by itself. Each one starts
//! off; the hub's review triggers are the Reviewer's alone; the ceilings
//! (`agent_triggers`) are shown, not set; when it wakes next and the quiet
//! hours sit below (`triggers_wake`).

use chrono::Utc;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::AgentPage;
use super::trigger_turns::hint;
use crate::data::agent_triggers::{TARGET_RUNS, Trigger};
use crate::data::agents::AgentRecord;
use crate::data::machine_care::{triggers_for, triggers_of};
use crate::i18n::{Args, Translate};
use crate::screens::sidebar::AgentPageData;
use crate::theme::ActiveTheme;
use crate::ui::{Icon, Switch};

impl AgentPage {
    fn trigger_row(
        &self,
        record: &AgentRecord,
        trigger: Trigger,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let on =
            triggers_of(&record.id, cx).is_some_and(|(triggers, id)| triggers.is_on(id, trigger));
        let key = trigger.id();
        let hint = hint(record, trigger, on, self.sidebar.read(cx), cx);
        let agent = record.clone();
        let page = cx.entity().downgrade();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                // The text gives way and wraps; the switch keeps its place.
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(cx.t(&format!("agents.triggers.{key}.title"))),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(19.5))
                            .text_color(colors.muted_foreground)
                            .child(hint),
                    ),
            )
            .child(div().flex_shrink_0().child(
                Switch::new(SharedString::from(format!("agent-trigger-{key}")), on).on_toggle(
                    move |on, _, cx| {
                        let _ = page
                            .update(cx, |page, cx| page.switch_trigger(&agent, trigger, on, cx));
                    },
                ),
            ))
            .into_any_element()
    }

    pub(super) fn triggers_card(
        &self,
        data: &AgentPageData,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let colors = cx.theme().colors.clone();
        let agent_id = data.agent.id.clone();
        let today = triggers_of(&agent_id, cx)
            .map(|(triggers, id)| triggers.runs_today(id, Utc::now()))
            .unwrap_or_default();
        let rows: Vec<AnyElement> = triggers_for(&data.agent, cx)
            .into_iter()
            .map(|trigger| self.trigger_row(&data.agent, trigger, cx))
            .collect();
        let pass = self.pass_box(&data.agent, cx);
        let wake = self.wake_rows(&agent_id, cx);
        let ceiling = self.ceiling_row(&agent_id, cx);
        let daily =
            triggers_of(&agent_id, cx).and_then(|(triggers, id)| triggers.daily_ceiling(id));
        let args = Args::default()
            .with("target", TARGET_RUNS.to_string())
            .with("today", today.to_string());
        let limits = match daily {
            Some(daily) => cx.t_with(
                "agents.triggers.limits",
                &args.with("daily", daily.to_string()),
            ),
            None => cx.t_with("agents.triggers.limitsNoCeiling", &args),
        };
        Some(
            Self::card(cx)
                .debug_selector(|| "agent-triggers".into())
                .flex()
                .flex_col()
                .gap(px(14.0))
                .p(px(20.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(Icon::new("zap").size(16.0).color(colors.muted_foreground))
                        .child(cx.t("agents.triggers.title")),
                )
                .children(rows)
                .children(pass)
                .children(wake)
                .children(ceiling)
                .child(
                    div()
                        .debug_selector(|| "agent-triggers-limits".into())
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(colors.muted_foreground)
                        .child(limits),
                )
                .into_any_element(),
        )
    }
}
