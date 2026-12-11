//! The team room's field, as Synara's composer: one line of words is a
//! pill — "+" to attach, the words, the round send — and it opens into a
//! box (words on top, the same buttons under them) once the words wrap or
//! carry an image, a reply or who is waiting. A frosted surface with a
//! hairline and a soft shadow; an approval sits right on top of it, as wide
//! (`room_dock`).

use gpui::{
    AnyElement, BoxShadow, Context, ExternalPaths, Focusable, PathPromptOptions, Window, div,
    point, prelude::*, px,
};

use super::room::TeamRoom;
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::theme::color::mix_oklab;
use crate::ui::{Icon, Tooltip, pulse_spinner};

/// The column's widest, as Synara's chat (46rem).
pub(super) const MAX_WIDTH: f32 = 736.0;
/// The box's corner (1.2rem); the approvals' dock on top of it takes the
/// same.
pub(super) const CORNER: f32 = 19.0;
/// The round buttons' side.
const ROUND: f32 = 28.0;

impl TeamRoom {
    /// "+": the system's file picker, several at once.
    fn open_picker(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(cx.t("composer.attachments.pickerTitle")),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |room, cx| room.add_paths(&paths, cx));
        })
        .detach();
    }

    /// Whether the field is a box this frame; once the words wrap it stays
    /// one until they are shorter than when they wrapped, so it does not
    /// flick between the two on the edge.
    fn field_is_box(&mut self, rich: bool, cx: &gpui::App) -> bool {
        let input = self.input.read(cx);
        let length = input.text().trim_end().len();
        if self.field_block.is_some_and(|from| length < from) {
            self.field_block = None;
        }
        if self.field_block.is_none() && !input.one_row() {
            self.field_block = Some(length);
        }
        rich || self.field_block.is_some()
    }

    fn plus_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let hover = colors.foreground.opacity(0.07);
        div()
            .debug_selector(|| "room-attach".into())
            .child(Tooltip::text(
                "room-attach-tip",
                div()
                    .id("room-attach")
                    .flex()
                    .size(px(ROUND))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_color(colors.muted_foreground)
                    .cursor_pointer()
                    .hover(move |plus| plus.bg(hover).text_color(colors.foreground))
                    .on_click(cx.listener(|room, _, _, cx| room.open_picker(cx)))
                    .child(Icon::new("plus").size(16.0).stroke(1.9)),
                cx.t("agents.room.attach"),
            ))
            .into_any_element()
    }

    fn send_button(&self, blank: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let off = blank || self.sending;
        div()
            .debug_selector(|| "room-send".into())
            .child(Tooltip::text(
                "room-send-tip",
                div()
                    .id("room-send")
                    .flex()
                    .size(px(ROUND))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(colors.foreground)
                    .text_color(colors.background)
                    .when(off && !self.sending, |send| send.opacity(0.35))
                    .when(!off, |send| {
                        send.cursor_pointer()
                            .hover(|send| send.opacity(0.85))
                            .on_click(cx.listener(|room, _, _, cx| room.send(cx)))
                    })
                    .child(if self.sending {
                        pulse_spinner("room-sending", 14.0).into_any_element()
                    } else {
                        Icon::new("arrow-up")
                            .size(15.0)
                            .stroke(2.3)
                            .into_any_element()
                    }),
                cx.t("agents.room.sendTip"),
            ))
            .into_any_element()
    }

    pub(super) fn composer(
        &mut self,
        dock: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let reply_chip = self.reply_chip(cx);
        let agents = self.sidebar.read(cx).agents().to_vec();
        let waiting = self.waiting_strip(&agents, cx);
        let drop_border = mix_oklab(colors.accent_calm, 0.7, colors.border);
        let (blank, rich_text) = {
            let input = self.input.read(cx);
            (
                input.text().trim().is_empty(),
                input.text().contains('\n') || !input.chips().is_empty(),
            )
        };
        let docked = dock.is_some();
        let rich = rich_text || docked || reply_chip.is_some() || waiting.is_some();
        let boxed = self.field_is_box(rich, cx);
        let handle = self.input.read(cx).focus_handle(cx);
        let focused = handle.contains_focused(window, cx);
        let border = if focused {
            colors.foreground.opacity(0.2)
        } else {
            colors.foreground.opacity(0.12)
        };
        let shadow = BoxShadow {
            color: colors.foreground.opacity(0.07),
            offset: point(px(0.0), px(4.0)),
            blur_radius: px(18.0),
            spread_radius: px(-6.0),
            inset: false,
        };
        let words = div()
            .id("room-field")
            .debug_selector(|| "room-field".into())
            .flex_1()
            .min_w_0()
            .text_size(px(14.0))
            .line_height(px(21.0))
            .text_color(colors.foreground)
            .cursor_text()
            .on_click(move |_, window, cx| window.focus(&handle, cx))
            .child(self.input.clone());
        let paused = self.paused_strip(cx);
        let plus = self.plus_button(cx);
        let send = self.send_button(blank, cx);
        let body = if boxed {
            div()
                .flex()
                .flex_col()
                .children(waiting)
                .children(reply_chip)
                .child(
                    words
                        .min_h(px(42.0))
                        .pl(px(14.0))
                        .pr(px(16.0))
                        .pt(px(12.0))
                        .pb(px(6.0)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(6.0))
                        .pb(px(6.0))
                        .child(plus)
                        .child(send),
                )
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .p(px(6.0))
                .child(plus)
                .child(words.px(px(4.0)))
                .child(send)
        };
        let card = div()
            .id("room-input")
            .debug_selector(|| "room-input".into())
            .relative()
            .on_drop(
                cx.listener(|room, paths: &ExternalPaths, _, cx| room.add_paths(paths.paths(), cx)),
            )
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(drop_border))
            .rounded(px(if boxed { CORNER } else { 999.0 }))
            .when(docked, |card| card.rounded_t(px(0.0)))
            .border_1()
            .border_color(border)
            .bg(mix_oklab(colors.card, 0.92, colors.background))
            .shadow(vec![shadow])
            .child(body)
            .children(self.mention_popup(window, cx));
        div()
            .flex_none()
            .px(px(24.0))
            .pt(px(6.0))
            .pb(px(18.0))
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(MAX_WIDTH))
                    .flex()
                    .flex_col()
                    .children(paused)
                    .children(dock)
                    .child(card),
            )
            .into_any_element()
    }
}
