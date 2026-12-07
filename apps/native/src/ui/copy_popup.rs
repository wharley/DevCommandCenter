//! "Copiar" (and more, `selection_popup`), where a right click on selected
//! text landed: the menu the conversation and the team room open over it.

use gpui::{
    AnyElement, App, ClickEvent, MouseButton, Pixels, Point, Window, anchored, deferred, div,
    prelude::*, px,
};

use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::Icon;

pub fn copy_popup(
    id: &'static str,
    at: Point<Pixels>,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let label = cx.t("native.copySelection");
    selection_popup(at, vec![(id, "copy", label, Box::new(on_copy))], cx)
}

/// One entry of the menu over a selection: its id, icon, label and press.
pub type SelectionItem = (
    &'static str,
    &'static str,
    gpui::SharedString,
    Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
);

/// The menu over a selection with more than "Copiar" ("Perguntar à parte").
pub fn selection_popup(at: Point<Pixels>, items: Vec<SelectionItem>, cx: &App) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let radius = cx.theme().radius;
    let (hover, foreground) = (colors.accent, colors.accent_foreground);
    let items = items.into_iter().map(|(id, icon, label, on_click)| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(radius.md)
            .px(px(8.0))
            .py(px(6.0))
            .text_size(px(13.0))
            .cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(foreground))
            // The press is the menu's, not a new selection under it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(on_click)
            .child(Icon::new(icon).size(14.0))
            .child(label)
    });
    let panel = div()
        .min_w(px(140.0))
        .p(px(4.0))
        .rounded(radius.lg)
        .border_1()
        .border_color(colors.border)
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .shadow_md()
        .children(items);
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.0))
            .child(panel),
    )
    .with_priority(2)
    .into_any_element()
}

/// The actions offered right where a selection was made (T3's selection
/// toolbar): the same entries as the menu, side by side in a small bar.
pub fn selection_bar(
    id: &'static str,
    at: Point<Pixels>,
    items: Vec<SelectionItem>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let radius = cx.theme().radius;
    let (hover, foreground) = (colors.accent, colors.accent_foreground);
    let items = items.into_iter().map(|(id, icon, label, on_click)| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .items_center()
            .gap(px(5.0))
            .rounded(radius.md)
            .px(px(9.0))
            .py(px(4.0))
            .text_size(px(12.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(foreground))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(on_click)
            .child(Icon::new(icon).size(13.0))
            .child(label)
    });
    let bar = div()
        .id(id)
        .debug_selector(move || id.into())
        .flex()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(radius.lg)
        .border_1()
        .border_color(colors.border)
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .shadow_md()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(items);
    deferred(
        anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.0))
            .child(bar),
    )
    .with_priority(2)
    .into_any_element()
}
