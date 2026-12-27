//! Paused, a strip over the field says so with "Retomar" (Synara's paused
//! banner over the composer): the person writing knows nothing wakes by
//! itself until then (`team_foot`).

use gpui::{AnyElement, Context, div, prelude::*, px};

use super::room::TeamRoom;
use super::team_foot::{paused_on, set_paused_on};
use crate::i18n::Translate;
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

impl TeamRoom {
    pub(super) fn paused_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !paused_on(self.place.as_deref(), cx) {
            return None;
        }
        let colors = cx.theme().colors.clone();
        Some(
            div()
                .debug_selector(|| "room-paused".into())
                .flex()
                .items_center()
                .gap(px(8.0))
                .mb(px(8.0))
                .pl(px(12.0))
                .pr(px(6.0))
                .py(px(6.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(colors.border)
                .bg(colors.foreground.opacity(0.04))
                .text_size(px(12.0))
                .text_color(colors.foreground)
                .child(Icon::new("pause").size(13.0).color(colors.muted_foreground))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(cx.t("agents.room.pausedStrip")),
                )
                .child(
                    Button::new("room-resume")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(|room, _, _, cx| {
                            set_paused_on(room.place.as_deref(), false, room.api.clone(), cx);
                            cx.notify();
                        }))
                        .child(cx.t("agents.room.resume")),
                )
                .into_any_element(),
        )
    }
}
