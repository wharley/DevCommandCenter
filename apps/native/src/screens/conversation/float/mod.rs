//! The conversation in a floating window (`docs/mockups/quick-composer.html`,
//! local): the same reading, sending and answering, drawn compact — the
//! person's bubbles, what the agent does one line a step, what it waits on
//! in the thread itself, what it changed at the end — over its composer.

mod asks;
mod facts;
mod rows;
#[cfg(test)]
mod tests;

pub(crate) use facts::{Phase, facts, span};

use std::rc::Rc;

use gpui::{AnyElement, Context, MouseButton, SharedString, Window, div, list, prelude::*, px};

use super::{ConversationEvent, ConversationView, delegation_card, system_rows};
use crate::data::conversation::Conversation;
use crate::i18n::Translate;
use crate::ui::{ListScrollbar, pulse_spinner};
use dcc_core::domain::timeline::{Annotation, Role, pending_permission_requests};

/// What a floating conversation shows before its first reading.
#[derive(Clone, Debug, Default)]
pub(crate) struct Floating {
    /// The prompt it was opened with.
    pub prompt: Option<SharedString>,
}

/// The first permission waiting on the person.
pub(super) fn first_permission(data: &Conversation) -> Option<String> {
    pending_permission_requests(&data.rows)
        .first()
        .map(|annotation| Annotation::id(annotation).to_string())
}

impl ConversationView {
    /// From now on drawn for a floating window.
    pub(crate) fn float(&mut self, prompt: Option<SharedString>, cx: &mut Context<Self>) {
        self.float = Some(Floating { prompt });
        self.composer.update(cx, |composer, cx| {
            composer.float = true;
            let placeholder = cx.t("floatChat.placeholder.working");
            composer.input.update(cx, |input, cx| {
                input.set_plain_chips();
                input.set_placeholder(placeholder, cx);
            });
        });
    }

    /// ⌘⏎: allows what waits on the person, unless they are writing (then
    /// it is their message's); whether it did.
    pub(crate) fn allow_waiting(&mut self, cx: &mut Context<Self>) -> bool {
        if self.writing(cx) {
            return false;
        }
        let Some(request) = self.data.as_deref().and_then(first_permission) else {
            return false;
        };
        self.respond_permission(request, true, cx);
        true
    }

    fn writing(&self, cx: &gpui::App) -> bool {
        !self.composer.read(cx).prompt(cx).trim().is_empty()
    }

    pub(super) fn float_item(
        &self,
        data: &Rc<Conversation>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if index == 0 {
            return div().h(px(16.0)).into_any_element();
        }
        let line = div().w_full().min_w_0().px(px(18.0));
        let Some(message) = data.rows.get(index - 1) else {
            return line
                .flex()
                .flex_col()
                .gap(px(12.0))
                .pb(px(16.0))
                .children(asks::permissions(self, data, cx))
                .children(asks::changes(data, cx))
                .into_any_element();
        };
        let content = match message.role {
            Role::User => match &message.hand_back {
                Some(hand_back) => system_rows::hand_back_row(self, message, hand_back, cx),
                None => rows::prompt(self, message, window, cx),
            },
            Role::Assistant => match rows::turn(self, data, message, window, cx) {
                Some(turn) => turn,
                None => return div().into_any_element(),
            },
            Role::System => match &message.delegation {
                Some(delegation) => {
                    delegation_card::delegation_card(self, data, message, delegation, window, cx)
                }
                None => system_rows::system_row(self, message, cx),
            },
        };
        line.pb(px(12.0)).child(content).into_any_element()
    }

    /// Before the first reading: the prompt already there, and the start.
    fn float_opening(&self, cx: &mut Context<Self>) -> AnyElement {
        let prompt = self.float.as_ref().and_then(|float| float.prompt.clone());
        div()
            .debug_selector(|| "float-opening".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .gap(px(12.0))
            .px(px(18.0))
            .pt(px(16.0))
            .children(prompt.map(|prompt| rows::bubble(prompt, cx)))
            .child(rows::line(
                pulse_spinner("float-opening", 12.0),
                cx.t("floatChat.starting"),
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn float_thread(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let empty = self.data.as_ref().is_none_or(|data| data.rows.is_empty());
        let jump = (!empty).then(|| self.scroll_jump(cx)).flatten();
        let body = if empty {
            self.float_opening(cx)
        } else {
            let (entity, selection) = (cx.entity(), self.selection.clone());
            list(self.list.clone(), move |index, window, cx| {
                crate::markdown::selection::within(&selection, || {
                    entity.update(cx, |view, cx| view.render_item(index, window, cx))
                })
            })
            .size_full()
            .into_any_element()
        };
        div()
            .id("float-conversation")
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|view, _: &crate::app::menus::EditCopy, _, cx| view.copy_selection(cx)),
            )
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::select_press))
                    .on_mouse_down(MouseButton::Right, cx.listener(Self::select_menu))
                    .on_mouse_move(cx.listener(Self::select_drag))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::select_release))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(Self::select_release))
                    .child(body)
                    .children(self.copy_menu(cx))
                    .children(self.image_viewer(window, cx))
                    .children(self.proof_dialog(cx))
                    .children(jump)
                    .when(!empty, |area| {
                        area.child(ListScrollbar::new(
                            "float-scrollbar",
                            self.list.clone(),
                            self.scrolled_at,
                        ))
                    }),
            )
            .child(self.composer.clone())
            .into_any_element()
    }

    /// "Ver mudanças": the main window shows them.
    fn see_changes(&mut self, cx: &mut Context<Self>) {
        cx.emit(ConversationEvent::SeeChanges);
    }
}
