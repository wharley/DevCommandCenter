//! Selecting the thread's text (`markdown::selection`): a press on prose
//! starts a selection and takes the keyboard so ⌘C copies it; dragging
//! extends it, a double click takes a word and a triple the block. A right
//! click on it offers "Copiar", "Responder" and "Perguntar à parte"; the
//! last two also show in a bar where the selection ended
//! (`reply_selection`). Anywhere else, a press drops it.

use gpui::{
    AnyElement, ClipboardItem, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Window,
};

use super::ConversationView;
use crate::i18n::Translate;

impl ConversationView {
    pub(super) fn select_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = self.copy_menu.take().is_some() | self.selection_bar.take().is_some();
        if self.selection.press(event.position, event.click_count) {
            window.focus(&self.focus, cx);
            cx.notify();
        } else if self.selection.clear() || menu {
            cx.notify();
        }
    }

    /// Something of the thread is selected, or its bar is up.
    #[cfg(test)]
    pub(crate) fn has_selection(&self) -> bool {
        !self.selection.is_empty() || self.selection_bar.is_some()
    }

    pub(super) fn select_drag(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button == Some(MouseButton::Left) && self.selection.drag(event.position) {
            cx.notify();
        }
    }

    pub(super) fn select_release(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection.dragging() {
            self.selection.release();
            self.offer_selection_bar(event.position);
            cx.notify();
        }
    }

    /// A right click on the selection opens "Copiar" there.
    pub(super) fn select_menu(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection.covers(event.position) {
            cx.stop_propagation();
            self.selection_bar = None;
            self.copy_menu = Some(event.position);
            cx.notify();
        }
    }

    /// ⌘C (or "Copiar"): the selected text to the clipboard.
    pub(super) fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.selection.text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        if self.copy_menu.take().is_some() {
            cx.notify();
        }
    }

    /// "Copiar", then "Responder" and "Perguntar à parte" while the
    /// conversation offers them (`reply_selection`).
    pub(super) fn copy_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at: Point<Pixels> = self.copy_menu?;
        let mut items: Vec<crate::ui::SelectionItem> = vec![(
            "conversation-copy-selection",
            "copy",
            cx.t("native.copySelection"),
            Box::new(cx.listener(|view, _, _, cx| view.copy_selection(cx))),
        )];
        items.extend(self.selection_actions(cx));
        Some(crate::ui::selection_popup(at, items, cx))
    }

    /// "Perguntar à parte" on a selection: a side question about it.
    pub(super) fn ask_aside_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.selection.text();
        if self.copy_menu.take().is_some() | self.selection_bar.take().is_some() {
            cx.notify();
        }
        if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
            self.ask_aside_about(text, window, cx);
        }
    }
}
