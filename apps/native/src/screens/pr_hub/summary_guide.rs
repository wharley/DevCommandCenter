//! In the summary's review card: what the Revisor left on this pull request
//! — its verdict and, on a large one, its reading guide with "Ler no
//! Código", which opens the code on the guide's first stop.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::PrHub;
use super::code::Tab;
use crate::agent::AgentAvatarView;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::theme::color::mix_srgb;
use crate::ui::Icon;
use crate::ui::verdict_chip::verdict_chip;

impl PrHub {
    /// The Revisor's line and its guide, when it left them here.
    pub(super) fn summary_guide(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.review.for_id != self.selected {
            return None;
        }
        let verdict = self.review.verdict;
        let guide = self.review.guide.as_ref();
        if verdict.is_none() && guide.is_none() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let reviewer = self.sources.reviewer.clone();
        let name = reviewer
            .as_ref()
            .map(|reviewer| reviewer.name.clone())
            .unwrap_or_else(|| cx.t("reviewThread.reviewer").to_string());
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(12.0))
            .children(reviewer.map(|reviewer| {
                AgentAvatarView::new("pr-summary-reviewer-avatar", &reviewer.avatar, None, 20.0)
            }))
            .child(div().font_weight(FontWeight::MEDIUM).child(name))
            .children(verdict.map(|verdict| verdict_chip("pr-summary-verdict", verdict, cx)));
        let strip = guide.map(|guide| {
            let first = guide
                .stops
                .first()
                .map(|stop| stop.title.clone())
                .unwrap_or_default();
            let looks = guide
                .stops
                .iter()
                .filter(|stop| stop.attention.is_some())
                .count();
            let mut hint = cx
                .t_with(
                    "pullRequests.guide.startWith",
                    &Args::default().with("title", first),
                )
                .to_string();
            if looks > 0 {
                hint.push_str(" · ");
                hint.push_str(&cx.t_with("pullRequests.guide.looks", &Args::count(looks as i64)));
            }
            div()
                .debug_selector(|| "pr-summary-guide".into())
                .flex()
                .items_center()
                .gap(px(10.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(colors.border)
                .bg(mix_srgb(colors.sidebar, 0.5, colors.background))
                .px(px(12.0))
                .py(px(10.0))
                .child(Icon::new("route").size(15.0).color(colors.muted_foreground))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .text_size(px(12.0))
                        .child(div().font_weight(FontWeight::MEDIUM).child(cx.t_with(
                            "pullRequests.guide.summaryTitle",
                            &Args::count(guide.stops.len() as i64),
                        )))
                        .child(div().text_color(colors.muted_foreground).child(hint)),
                )
                .child(
                    div()
                        .id("pr-summary-read-guide")
                        .debug_selector(|| "pr-summary-read-guide".into())
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.0))
                        .h(px(26.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .bg(colors.foreground)
                        .text_color(colors.background)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|button| button.opacity(0.9))
                        .on_click(cx.listener(|hub, _, window, cx| hub.read_guide(window, cx)))
                        .child(cx.t("pullRequests.guide.readInCode"))
                        .child(Icon::new("arrow-right").size(12.0).color(colors.background)),
                )
        });
        Some(
            div()
                .debug_selector(|| "pr-summary-reviewer".into())
                .flex()
                .flex_col()
                .gap(px(10.0))
                .pt(px(10.0))
                .border_t_1()
                .border_color(colors.border.opacity(0.6))
                .child(line)
                .children(strip)
                .into_any_element(),
        )
    }

    /// "Ler no Código": the code, on the guide's first stop.
    pub(crate) fn read_guide(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(stop) = self
            .review
            .guide
            .as_ref()
            .and_then(|guide| guide.stops.first())
        else {
            return;
        };
        let path = stop
            .points
            .first()
            .map(|point| point.path.clone())
            .or_else(|| stop.files.first().cloned());
        self.review.guide_list = false;
        if let Some(path) = path {
            self.choose_file(path, cx);
        }
        self.set_tab(Tab::Code, cx);
        self.review.focus.focus(window, cx);
    }
}
