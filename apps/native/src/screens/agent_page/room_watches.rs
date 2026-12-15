//! A watch's wake in the team room (`dcc_core::domain::agent_watch`): the
//! turn DCC sends when something an agent watches changed, or its
//! check-back came, shows as one line ("Vigia · PR acme/app#12 — checks:
//! pending → failing (lint)"), never as the person's words.

use dcc_core::domain::agent_watch::watch_line;
use gpui::{AnyElement, Context, div, prelude::*, px};

use super::room::TeamRoom;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

impl TeamRoom {
    pub(super) fn watch_wake_line(
        &self,
        index: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (watch, about) = watch_line(text)?;
        let colors = cx.theme().colors.clone();
        let (icon, key) = if watch {
            ("eye", "agents.watches.line")
        } else {
            ("alarm-clock", "agents.watches.checkBackLine")
        };
        Some(
            div()
                .debug_selector(move || format!("room-watch-{index}"))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(Icon::new(icon).size(12.0).color(colors.muted_foreground))
                .child(
                    div()
                        .truncate()
                        .child(cx.t_with(key, &Args::default().with("about", about.to_string()))),
                )
                .into_any_element(),
        )
    }
}
