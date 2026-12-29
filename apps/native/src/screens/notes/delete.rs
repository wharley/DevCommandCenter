//! "Excluir esta anotação?", over the page or the balloons.

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::NotesWorkspace;
use crate::i18n::{Args, Translate};
use crate::ui::{Button, ButtonSize, ButtonVariant, Dialog};

impl NotesWorkspace {
    /// "Excluir esta anotação?"
    pub(super) fn delete_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.delete_ids.is_empty() {
            return None;
        }
        let close = cx.entity().downgrade();
        let busy = self.busy;
        Some(
            Dialog::new("notes-delete", move |_, cx| {
                let _ = close.update(cx, |workspace, cx| workspace.cancel_delete(cx));
            })
            .child(
                div()
                    .debug_selector(|| "notes-delete".into())
                    .child(crate::ui::dialog_header(
                        cx.t_with(
                            "notes.deleteTitle",
                            &Args::count(self.delete_ids.len() as i64),
                        ),
                        Some(cx.t("notes.deleteDescription")),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        Button::new("notes-delete-cancel")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Default)
                            .disabled(busy)
                            .on_click(
                                cx.listener(|workspace, _, _, cx| workspace.cancel_delete(cx)),
                            )
                            .child(cx.t("notes.cancel")),
                    )
                    .child(
                        Button::new("notes-delete-confirm")
                            .variant(ButtonVariant::Destructive)
                            .size(ButtonSize::Default)
                            .disabled(busy)
                            .on_click(
                                cx.listener(|workspace, _, _, cx| workspace.confirm_delete(cx)),
                            )
                            .child(cx.t("notes.delete")),
                    ),
            )
            .into_any_element(),
        )
    }
}
