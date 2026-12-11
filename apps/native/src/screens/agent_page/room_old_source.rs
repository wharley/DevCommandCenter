//! A source's news from before sources left DCC
//! (`dcc_core::domain::old_source_line`): conversations keep those lines,
//! and each shows as one quiet line ("Fonte · Slack — menções a mim")
//! instead of the prompt it was.

use dcc_core::domain::old_source_line::source_request;
use gpui::{AnyElement, Context, div, prelude::*, px};

use super::room::TeamRoom;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

impl TeamRoom {
    /// An old source's news, as one line.
    pub(super) fn source_line(
        &self,
        index: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (watch, connector) = source_request(text)?;
        let colors = cx.theme().colors.clone();
        Some(
            div()
                .debug_selector(move || format!("room-source-{index}"))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(Icon::new("radar").size(12.0).color(colors.muted_foreground))
                .child(
                    div().truncate().child(
                        cx.t_with(
                            "agents.sources.line",
                            &Args::default()
                                .with("connector", connector.to_string())
                                .with("watch", watch.to_string()),
                        ),
                    ),
                )
                .into_any_element(),
        )
    }
}
