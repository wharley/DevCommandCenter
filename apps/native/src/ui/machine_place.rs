//! Where a task of another machine runs: its server icon and the machine's
//! name, struck out while it does not answer. This computer's tasks show
//! none of it (`docs/mockups/tarefa-na-maquina.html`, local).

use gpui::{App, Div, FontWeight, SharedString, div, prelude::*, px};

use super::Icon;
use crate::data::machine_places::Place;
use crate::theme::ActiveTheme;

/// `name` with the machine's icon, at the text size of the line it is in;
/// the name is cut where the line lets the tag shrink.
pub fn machine_tag(place: &Place, name: impl Into<SharedString>, size: f32, cx: &App) -> Div {
    let colors = &cx.theme().colors;
    let color = if place.connected {
        colors.foreground.opacity(0.85)
    } else {
        colors.muted_foreground
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(3.0))
        .text_color(color)
        .when(place.connected, |tag| tag.font_weight(FontWeight::MEDIUM))
        .child(
            Icon::new(if place.connected {
                "server"
            } else {
                "server-off"
            })
            .size(size + 1.0)
            .stroke(1.8),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(size))
                .child(name.into()),
        )
}
