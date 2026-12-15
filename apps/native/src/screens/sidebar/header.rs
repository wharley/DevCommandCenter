//! The code column and floating terminal toggles, beside "Nova tarefa".

use gpui::{Context, div, prelude::*, px};

use super::{Sidebar, SidebarEvent};
use crate::i18n::Translate;
use crate::ui::tooltip::Side;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Icon, Tooltip, command_key, option_key, shortcut_keys,
};

/// `CodeColumnToggle`: the label with its shortcut (⌘⇧E). The column itself
/// comes with the code screen, so it always reads "show".
pub fn code_column_toggle(
    id: &'static str,
    side: Side,
    cx: &mut Context<Sidebar>,
) -> gpui::AnyElement {
    let button = Button::new(id)
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXs)
        .muted()
        .child(Icon::new("folder-tree").stroke(1.8))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::ToggleCodeColumn)));
    Tooltip::new(format!("tip-{id}"), button, |_, cx| {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(cx.t("codeColumn.open"))
            .child(shortcut_keys(&[command_key(), "Shift", "E"], cx))
            .into_any_element()
    })
    .side(side)
    .into_any_element()
}

/// The floating terminal's button (⌘⌥T): always there, task or not.
pub fn floating_terminal_toggle(
    id: &'static str,
    side: Side,
    cx: &mut Context<Sidebar>,
) -> gpui::AnyElement {
    let button = Button::new(id)
        .variant(ButtonVariant::Ghost)
        .size(ButtonSize::IconXs)
        .muted()
        .child(Icon::new("square-terminal").stroke(1.8))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::ToggleFloatingTerminal)));
    Tooltip::new(format!("tip-{id}"), button, |_, cx| {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(cx.t("floatingTerminal.open"))
            .child(shortcut_keys(&[command_key(), option_key(), "T"], cx))
            .into_any_element()
    })
    .side(side)
    .into_any_element()
}
