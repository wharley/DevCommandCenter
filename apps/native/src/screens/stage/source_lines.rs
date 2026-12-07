//! A block's source on the stage, read-only and numbered (the diagram's
//! and the HTML preview's "Código"); a marked line is tinted.

use gpui::{AnyElement, App, SharedString, div, prelude::*, px};

use crate::theme::ActiveTheme;

pub(super) fn source_lines(
    id: &'static str,
    source: &str,
    marked: Option<usize>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let mono = cx.theme().fonts.mono.clone();
    let rows = source.split('\n').enumerate().map(|(index, line)| {
        // As wide as its text (at least the view): the scroll only measures
        // its direct children, so a long line must widen the row itself.
        div()
            .flex()
            .debug_selector(move || format!("{id}-line-{}", index + 1))
            .flex_shrink_0()
            .min_w_full()
            .when(marked == Some(index + 1), |row| {
                row.bg(colors.destructive.opacity(0.1))
            })
            .child(
                div()
                    .w(px(40.0))
                    .pr(px(12.0))
                    .flex_shrink_0()
                    .text_right()
                    .text_color(colors.muted_foreground.opacity(0.6))
                    .child(SharedString::from((index + 1).to_string())),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .child(SharedString::from(line.to_string())),
            )
    });
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex_1()
        .min_h_0()
        .overflow_scroll()
        .flex()
        .flex_col()
        .items_start()
        .py(px(12.0))
        .font_family(mono)
        .text_size(px(12.5))
        .line_height(gpui::relative(1.6))
        .text_color(colors.foreground)
        .children(rows)
        .into_any_element()
}
