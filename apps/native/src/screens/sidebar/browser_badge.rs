//! The row's activity pills: what runs for the task out of sight. The
//! terminal one counts programs in its shells; the Browser one says its
//! agent is working its page now, on screen or behind another task.

use std::collections::BTreeSet;

use gpui::{App, Context, SharedString, div, prelude::*, px};

use super::Sidebar;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Icon, Tooltip, tabular_nums};

impl Sidebar {
    /// The tasks whose agent is in their Browser, as the shell last saw.
    pub fn set_browser_agents(&mut self, tasks: BTreeSet<String>, cx: &mut Context<Self>) {
        if self.browser_agents != tasks {
            self.browser_agents = tasks;
            cx.notify();
        }
    }

    pub(crate) fn agent_in_browser(&self, task_id: &str) -> bool {
        self.browser_agents.contains(task_id)
    }
}

/// A sky pill with `icon` and, when given, a count; `tooltip` on hover.
pub(super) fn pill(
    id: SharedString,
    selector: &'static str,
    icon: &'static str,
    count: Option<usize>,
    tooltip: SharedString,
    cx: &App,
) -> gpui::AnyElement {
    let dark = cx.theme().appearance == crate::theme::Appearance::Dark;
    let badge = div()
        .debug_selector(move || selector.into())
        .flex()
        .h(px(16.0))
        .flex_shrink_0()
        .items_center()
        .gap(px(4.0))
        .rounded_full()
        .bg(tw::SKY_500.alpha(0.12))
        .px(px(6.0))
        .text_size(px(9.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .font_features(tabular_nums())
        .text_color(if dark { tw::SKY_300 } else { tw::SKY_700 }.hsla())
        .child(Icon::new(icon).size(10.0))
        .when_some(count, |badge, count| badge.child(count.to_string()));
    Tooltip::new(id, badge, move |_, _| {
        div().child(tooltip.clone()).into_any_element()
    })
    .into_any_element()
}

/// The pill of an agent working the task's Browser.
pub(super) fn render(task_id: &str, cx: &App) -> gpui::AnyElement {
    pill(
        SharedString::from(format!("sidebar-browser-agent-{task_id}")),
        "sidebar-browser-agent",
        "globe",
        None,
        cx.t("sidebar.agentInBrowser"),
        cx,
    )
}
