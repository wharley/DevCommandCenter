//! The picked note on the page: the same fields and actions as its balloon,
//! laid out beside the list. The workspace makes one for the note selected
//! and drops it with the page, so a balloon never holds older text.

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, Subscription, Window, div,
    prelude::*, px, relative,
};

use super::balloon::{BalloonEvent, NoteBalloon};
use super::{NotesEvent, NotesWorkspace};
use crate::data::note_balloons::default_position;
use crate::data::notes::ProjectNote;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, Tooltip};

/// How wide a note reads, at most.
const TEXT_WIDTH: f32 = 680.0;
/// What stands around the text: the heads, title, origin and actions; and
/// the saved context.
const AROUND: f32 = 330.0;
const CONTEXT: f32 = 190.0;

pub struct Editor {
    pub balloon: Entity<NoteBalloon>,
    _events: [Subscription; 2],
}

impl NotesWorkspace {
    pub fn select_note(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected = Some(id.to_string());
        cx.notify();
    }

    /// The filters moved: the first of what they show is picked.
    pub(super) fn reselect(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        cx.notify();
    }

    /// The editor follows the selection. A note being written stays picked
    /// even when its new text no longer matches the search.
    pub(super) fn follow_selection(
        &mut self,
        shown: &[ProjectNote],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept = self.selected.as_ref().and_then(|id| {
            let notes = &self.store.read(cx).notes;
            notes.iter().find(|note| &note.id == id).cloned()
        });
        let note = kept.or_else(|| shown.first().cloned());
        self.selected = note.as_ref().map(|note| note.id.clone());
        let Some(note) = note else {
            self.drop_editor(cx);
            return;
        };
        let current = self.editor.as_ref().map(|editor| &editor.balloon);
        if current.is_none_or(|balloon| balloon.read(cx).note_id != note.id) {
            self.drop_editor(cx);
            let (store, state) = (self.store.clone(), default_position(0, self.viewport_width));
            let balloon = cx.new(|cx| NoteBalloon::new(&note, store, state, window, cx));
            let events = [
                cx.subscribe(&balloon, |workspace, balloon, event, cx| {
                    let id = balloon.read(cx).note_id.clone();
                    workspace.detail_event(&id, event, cx);
                }),
                cx.observe(&balloon, |_, _, cx| cx.notify()),
            ];
            if self.focus_note.as_deref() == Some(note.id.as_str()) {
                self.focus_note = None;
                let title = balloon.read(cx).title.clone();
                cx.defer_in(window, move |_, window, cx| {
                    window.focus(&title.read(cx).focus_handle(cx), cx);
                });
            }
            self.editor = Some(Editor {
                balloon,
                _events: events,
            });
        }
        let reason = self.use_reason(&note, cx);
        if let Some(editor) = &self.editor {
            editor
                .balloon
                .update(cx, |balloon, _| balloon.use_reason = reason);
        }
    }

    /// What was typed is saved before the fields go.
    pub(super) fn drop_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.take() {
            let id = editor.balloon.read(cx).note_id.clone();
            self.store.update(cx, |store, cx| store.flush(&id, cx));
        }
    }

    fn detail_event(&mut self, id: &str, event: &BalloonEvent, cx: &mut Context<Self>) {
        match event {
            // Completed or opened again: it left this tab.
            BalloonEvent::Close => self.reselect(cx),
            BalloonEvent::Delete => self.ask_delete(vec![id.to_string()], cx),
            BalloonEvent::Use => self.use_note(id, cx),
            BalloonEvent::CreateTask => self.create_task(id, cx),
            BalloonEvent::Float => {
                self.show(id, cx);
                cx.emit(NotesEvent::ClosePage);
            }
            BalloonEvent::Grab(_) | BalloonEvent::Nudge(..) | BalloonEvent::Placed(_) => {}
        }
    }
}

impl NoteBalloon {
    pub(super) fn detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(note) = self.note(cx) else {
            return div().into_any_element();
        };
        // The text takes what the window leaves and scrolls inside it.
        let context = if note.context_snapshot.is_empty() {
            0.0
        } else {
            CONTEXT
        };
        let room = (f32::from(window.viewport_size().height) - AROUND - context).max(160.0);
        self.content
            .update(cx, |content, _| content.set_max_height(room));
        div()
            .debug_selector(|| "note-detail".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.detail_body(&note, cx))
            .child(self.detail_actions(&note, cx))
            .into_any_element()
    }

    fn detail_body(&self, note: &ProjectNote, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let pin = Button::new("note-detail-pin")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .muted()
            .current(note.pinned)
            .on_click(cx.listener(|note, _, _, cx| note.toggle_pin(cx)))
            .child(Icon::new("pin").size(13.0))
            .child(cx.t(if note.pinned {
                "notes.pinnedShort"
            } else {
                "notes.pinShort"
            }));
        let pin = Tooltip::text(
            "note-detail-pin-tip",
            pin,
            cx.t(if note.pinned {
                "notes.unpin"
            } else {
                "notes.pin"
            }),
        );
        let origin = |icon: &'static str, text: String| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(6.0))
                .child(Icon::new(icon).size(13.0))
                .child(div().min_w_0().truncate().child(text))
        };
        let source = if note.source_task_title.is_empty() {
            cx.t("notes.projectNote").to_string()
        } else {
            note.source_task_title.clone()
        };
        let deleted = !note.source_task_title.is_empty() && note.source_workspace_id.is_none();
        div()
            .id("note-detail-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(32.0))
            .py(px(22.0))
            .child(
                div()
                    .max_w(px(TEXT_WIDTH))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .mr_auto()
                                    .flex()
                                    .gap(px(4.0))
                                    .children(self.swatches(note, cx)),
                            )
                            .child(pin)
                            .child(
                                Button::new("note-detail-float")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .muted()
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(BalloonEvent::Float)),
                                    )
                                    .child(Icon::new("arrow-up-right").size(13.0))
                                    .child(cx.t("notes.openBalloon")),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "note-title".into())
                            .text_size(px(20.0))
                            .line_height(px(28.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap(px(12.0))
                            .text_size(px(12.0))
                            .text_color(colors.muted_foreground)
                            .child(origin("folder", note.project_name.clone()))
                            .child(origin("message-circle", source))
                            .when(deleted, |line| {
                                line.child(
                                    div()
                                        .flex_none()
                                        .opacity(0.65)
                                        .child(cx.t("notes.sourceDeleted")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .debug_selector(|| "note-content".into())
                            .min_h(px(120.0))
                            .text_size(px(13.5))
                            .line_height(relative(1.7))
                            .child(self.content.clone()),
                    )
                    .when(!note.context_snapshot.is_empty(), |body| {
                        body.child(
                            div()
                                .rounded(px(10.0))
                                .border_1()
                                .border_color(edge)
                                .bg(colors.muted.opacity(0.4))
                                .px(px(13.0))
                                .py(px(11.0))
                                .text_size(px(12.0))
                                .child(
                                    div()
                                        .mb(px(3.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(cx.t("notes.savedContext")),
                                )
                                .child(
                                    div()
                                        .id("note-detail-context")
                                        .debug_selector(|| "note-detail-context".into())
                                        .max_h(px(130.0))
                                        .overflow_y_scroll()
                                        .line_height(relative(1.6))
                                        .text_color(colors.muted_foreground)
                                        .child(note.context_snapshot.clone()),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn detail_actions(&self, note: &ProjectNote, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let edge = crate::ui::surface_edge(cx.theme());
        let blank = note.title.trim().is_empty() && note.content.trim().is_empty();
        let done = note.status == "completed";
        div()
            .flex_none()
            .border_t_1()
            .border_color(edge)
            .px(px(32.0))
            .py(px(12.0))
            .children(self.use_reason.clone().map(|reason| {
                div()
                    .mb(px(10.0))
                    .text_size(px(11.5))
                    .text_color(colors.muted_foreground)
                    .child(reason)
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("note-detail-task")
                            .size(ButtonSize::Sm)
                            .disabled(blank)
                            .on_click(cx.listener(|note, _, _, cx| note.create_task(cx)))
                            .child(Icon::new("list-plus").size(14.0))
                            .child(cx.t("notes.createTask")),
                    )
                    .child(
                        Button::new("note-detail-use")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .disabled(blank || self.use_reason.is_some())
                            .on_click(cx.listener(|note, _, _, cx| note.use_here(cx)))
                            .child(Icon::new("message-circle").size(14.0))
                            .child(cx.t("notes.useHere")),
                    )
                    .child(
                        Button::new("note-detail-done")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|note, _, _, cx| note.toggle_done(cx)))
                            .child(
                                Icon::new(if done { "rotate-ccw" } else { "check-check" })
                                    .size(14.0),
                            )
                            .child(cx.t(if done {
                                "notes.reopenShort"
                            } else {
                                "notes.completeShort"
                            })),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .child(self.save_status(note, cx)),
                    )
                    .child(
                        Button::new("note-detail-delete")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .text_color(colors.destructive)
                            .hover_text_color(colors.destructive)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(BalloonEvent::Delete)))
                            .child(Icon::new("trash-2").size(14.0))
                            .child(cx.t("notes.delete")),
                    ),
            )
            .into_any_element()
    }
}
