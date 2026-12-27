//! "Excluir agente" in "Editar …": the agent leaves the team after the
//! person confirms, as a mate is removed in Synara ("asks first"). Its
//! conversations and tasks stay; its routines and triggers stop. Never on
//! the Coordinator, who every request reaches; on the Reviewer the
//! confirmation says pull request reviews stop, since it does not come back
//! on its own.

use dcc_core::domain::agent::REVIEWER_PRESET;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::editor::{AgentEditor, EditorEvent};
use crate::data::agent_place::own;
use crate::data::desktop_api::{ApiError, DesktopApi, encode};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{
    Button, ButtonSize, ButtonVariant, Dialog, Toaster, dialog_footer, dialog_header, spinner,
};

impl DesktopApi {
    /// "Excluir agente".
    pub fn delete_agent(&self, id: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/agents/{}/delete", encode(own(id))),
            &serde_json::json!({}),
        )
        .map(|_| ())
    }
}

/// Whether "Excluir agente" shows: a stored agent, never the Coordinator.
pub(crate) fn may_delete(id: &str, preset: Option<&str>) -> bool {
    !id.is_empty() && preset != Some(GUIDE_PRESET)
}

impl AgentEditor {
    /// The footer's left side: "Excluir agente", for an agent that may go.
    pub(super) fn delete_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !may_delete(&self.agent.id, self.agent.preset.as_deref()) {
            return None;
        }
        Some(
            Button::new("agent-editor-delete")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Default)
                .text_size(14.0)
                .text_color(cx.theme().colors.destructive)
                .hover_text_color(cx.theme().colors.destructive)
                .disabled(self.saving || self.deleting)
                .on_click(cx.listener(|editor, _, _, cx| {
                    editor.confirm_delete = true;
                    cx.notify();
                }))
                .child(cx.t("agents.editor.delete"))
                .into_any_element(),
        )
    }

    /// "Excluir {{agent}}?", with what leaving the team means.
    pub(super) fn delete_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirm_delete {
            return None;
        }
        let close = cx.entity().downgrade();
        let reviewer = self.agent.preset.as_deref() == Some(REVIEWER_PRESET);
        let body = cx.t(if reviewer {
            "agents.editor.deleteReviewerBody"
        } else {
            "agents.editor.deleteBody"
        });
        let deleting = self.deleting;
        Some(
            Dialog::new("agent-delete-confirm", move |_, cx| {
                let _ = close.update(cx, |editor, cx| {
                    editor.confirm_delete = false;
                    cx.notify();
                });
            })
            .close_button(false)
            .child(dialog_header(
                cx.t_with(
                    "agents.editor.deleteTitle",
                    &Args::default().with("agent", self.agent.name.clone()),
                ),
                Some(body),
                cx,
            ))
            .child(dialog_footer(
                [
                    Button::new("agent-delete-cancel")
                        .variant(ButtonVariant::Outline)
                        .disabled(deleting)
                        .on_click(cx.listener(|editor, _, _, cx| {
                            editor.confirm_delete = false;
                            cx.notify();
                        }))
                        .child(cx.t("agents.editor.cancel"))
                        .into_any_element(),
                    Button::new("agent-delete-ok")
                        .variant(ButtonVariant::Destructive)
                        .disabled(deleting)
                        .on_click(cx.listener(|editor, _, _, cx| editor.delete(cx)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(deleting, |label| {
                                    label.child(spinner("agent-deleting", 16.0))
                                })
                                .child(cx.t("agents.editor.deleteConfirm")),
                        )
                        .into_any_element(),
                ],
                cx,
            ))
            .into_any_element(),
        )
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if self.deleting {
            return;
        }
        let Some(api) = self.api.clone() else {
            Toaster::error(cx.t("native.desktopClosed"), cx);
            return;
        };
        let id = self.agent.id.clone();
        self.deleting = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let deleted = cx
                .background_executor()
                .spawn(async move {
                    api.delete_agent(&id)?;
                    api.read_back();
                    Ok::<_, ApiError>(())
                })
                .await;
            let _ = this.update(cx, |editor, cx| {
                editor.deleting = false;
                editor.confirm_delete = false;
                match deleted {
                    Ok(()) => {
                        cx.emit(EditorEvent::Deleted);
                        cx.emit(EditorEvent::Closed);
                    }
                    Err(error) => Toaster::error(error.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_may_leave_the_team_but_the_coordinator() {
        assert!(may_delete("a1", None));
        assert!(may_delete("a1", Some(REVIEWER_PRESET)));
        assert!(!may_delete("a1", Some(GUIDE_PRESET)));
        // "Novo agente" has nothing to delete yet.
        assert!(!may_delete("", None));
    }
}
