//! Where the conversation meets "À parte": the header's pill, the ways in
//! (⌘⇧B, a reply's hover action, `/btw`) and the panel beside the thread,
//! or over it when the conversation is narrow.

use gpui::{AnyElement, Context, Window, div, prelude::*, px};

use super::view::{PANEL_WIDTH, shortcut_tip};
use crate::i18n::{Args, Translate};
use crate::screens::conversation::ConversationView;
use crate::theme::ActiveTheme;
use crate::ui::Icon;

/// `command_key()`, as a constant for the tooltips' key lists.
pub(crate) const CMD: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

/// Below this much room for the thread beside it, the panel goes over the
/// conversation instead of squeezing it.
const NARROW: f32 = 900.0;

impl ConversationView {
    /// ⌘⇧B and the header's pill.
    pub fn toggle_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.side.update(cx, |side, cx| side.toggle(window, cx));
    }

    /// "Perguntar à parte" on a reply: a new side question about `quote`.
    pub(crate) fn ask_aside_about(
        &mut self,
        quote: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.side
            .update(cx, |side, cx| side.ask_about(Some(quote), None, window, cx));
    }

    /// "À parte · N" in the header, once there is one or the panel is open.
    pub(crate) fn side_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = self.side.read(cx);
        let (open, count, answering) = (side.open, side.count(), side.answering());
        if !open && count == 0 {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let label = if count == 0 {
            cx.t("sideQuestion.title")
        } else {
            cx.t_with("sideQuestion.pill", &Args::count(count as i64))
        };
        let calm = colors.accent_calm;
        let pill = div()
            .id("header-side-questions")
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.0))
            .h(px(28.0))
            .px(px(10.0))
            .rounded(px(14.0))
            .border_1()
            .text_size(px(12.0))
            .cursor_pointer()
            .when(open, |pill| {
                pill.border_color(calm)
                    .bg(calm.opacity(0.08))
                    .text_color(calm)
            })
            .when(!open, |pill| {
                pill.border_color(colors.border)
                    .text_color(colors.muted_foreground)
                    .hover(|style| style.bg(colors.muted).text_color(colors.foreground))
            })
            .on_click(cx.listener(|view, _, window, cx| view.toggle_side_panel(window, cx)))
            .child(Icon::new("message-circle").size(13.0))
            .child(label)
            .when(answering, |pill| {
                pill.child(div().size(px(6.0)).rounded_full().bg(colors.info))
            });
        Some(shortcut_tip(
            "header-side-questions-tip".into(),
            pill,
            "sideQuestion.toggle",
            &[CMD, "Shift", "B"],
        ))
    }

    /// The thread's column with the panel beside it, or over it when narrow.
    pub(crate) fn with_side_panel(
        &self,
        thread: AnyElement,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.side.read(cx).open {
            return thread;
        }
        // `width` is the thread's own: with the panel beside it, the panel's
        // share counts too.
        let beside = &self.side.read(cx).beside;
        let total = width + if beside.get() { PANEL_WIDTH } else { 0.0 };
        let narrow = width > 0.0 && total < NARROW;
        beside.set(!narrow);
        let panel = self.side.clone();
        if narrow {
            let colors = cx.theme().colors.clone();
            return div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(thread)
                .child(
                    div()
                        .id("side-panel-scrim")
                        .absolute()
                        .inset_0()
                        .bg(gpui::black().opacity(0.18))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.side.update(cx, |side, cx| side.close(window, cx))
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .max_w(px(PANEL_WIDTH))
                        .shadow(vec![gpui::BoxShadow {
                            color: colors.foreground.opacity(0.12),
                            offset: gpui::point(px(-8.0), px(0.0)),
                            blur_radius: px(24.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                        .child(panel),
                )
                .into_any_element();
        }
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(thread)
            .child(panel)
            .into_any_element()
    }
}
