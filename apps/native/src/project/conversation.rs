//! The face of a conversation without a project: a balloon where a
//! project's mascot would be.

use gpui::{AnyElement, App, div, prelude::*, px};

use crate::theme::ActiveTheme;
use crate::ui::Icon;

pub fn conversation_tile(side: f32, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(|| "conversation-tile".into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded(px(side * 0.27))
        .bg(colors.muted)
        .child(
            Icon::new("message-circle")
                .size((side * 0.58).round())
                .stroke(1.8)
                .color(colors.muted_foreground),
        )
        .into_any_element()
}
