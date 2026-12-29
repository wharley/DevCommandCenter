//! A page with a list and the picked item beside it (Anotações, Skills):
//! the title over both, the list's column with an edge, and its search.

use gpui::{
    AnyElement, App, Div, Entity, FontWeight, SharedString, Window, div, prelude::*, px, relative,
};

use super::text_input::TextInput;
use super::{Icon, surface_edge};
use crate::theme::ActiveTheme;

/// The list's width, and in a narrow window.
const LIST_WIDTH: f32 = 340.0;
const LIST_NARROW: f32 = 300.0;
const NARROW: f32 = 1000.0;

/// `above`: the title and what goes across the page, in order.
pub fn list_page(
    id: &'static str,
    above: Vec<AnyElement>,
    list: impl IntoElement,
    detail: impl IntoElement,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let colors = &cx.theme().colors;
    let width = if f32::from(window.viewport_size().width) < NARROW {
        LIST_NARROW
    } else {
        LIST_WIDTH
    };
    div()
        .id(id)
        .debug_selector(move || id.into())
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
        .text_size(px(14.0))
        .line_height(relative(1.45))
        .children(above)
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .w(px(width))
                        .min_h_0()
                        .border_r_1()
                        .border_color(surface_edge(cx.theme()))
                        .child(list),
                )
                .child(div().flex().flex_1().min_w_0().min_h_0().child(detail)),
        )
        .into_any_element()
}

/// The page's title and the line under it; its actions go in as a child,
/// and fall to a line of their own when they do not fit.
pub fn page_head(title: SharedString, description: SharedString, cx: &App) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_none()
        .items_center()
        .gap_x(px(18.0))
        .gap_y(px(12.0))
        .px(px(28.0))
        .pt(px(22.0))
        .pb(px(16.0))
        .border_b_1()
        .border_color(surface_edge(cx.theme()))
        .child(
            div()
                .flex_1()
                .min_w(px(290.0))
                .child(
                    div()
                        .text_size(px(20.0))
                        .line_height(px(26.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(4.0))
                        .text_size(px(12.5))
                        .line_height(px(19.0))
                        .text_color(cx.theme().colors.muted_foreground)
                        .child(description),
                ),
        )
}

pub fn search_field(id: &'static str, input: Entity<TextInput>, cx: &App) -> AnyElement {
    let colors = &cx.theme().colors;
    div()
        .debug_selector(move || id.into())
        .flex()
        .items_center()
        .gap(px(8.0))
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(colors.border)
        .bg(colors.popover)
        .text_color(colors.muted_foreground)
        .child(Icon::new("search").size(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.5))
                .text_color(colors.foreground)
                .child(input),
        )
        .into_any_element()
}
