//! A task started from an issue: `#142` beside the title, and on a click
//! the issue as last read — repo, state, title — with "Abrir no GitHub" and
//! "Ver no hub".

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use crate::data::issue_hub::TaskIssue;
use crate::i18n::Translate;
use crate::screens::conversation::{ConversationEvent, ConversationView};
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::popover::{Popover, PopoverAlign};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon};

impl ConversationView {
    pub(super) fn issue_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let issue = self.data()?.issue.clone()?;
        let colors = cx.theme().colors.clone();
        let dark = cx.theme().appearance == Appearance::Dark;
        let state = if issue.open {
            if dark { tw::GREEN_400 } else { tw::GREEN_700 }.hsla()
        } else {
            if dark { tw::VIOLET_400 } else { tw::VIOLET_600 }.hsla()
        };
        let trigger = div()
            .id("header-issue")
            .debug_selector(|| "header-issue".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.0))
            .h(px(22.0))
            .px(px(8.0))
            .rounded_full()
            .border_1()
            .border_color(colors.border)
            .bg(colors.muted.opacity(0.5))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(colors.foreground)
            .cursor_pointer()
            .hover(|chip| chip.bg(colors.muted))
            .child(Icon::new("circle-dot").size(11.0).stroke(2.4).color(state))
            .child(format!("#{}", issue.number));
        let card = card(&issue, state, cx);
        let view = cx.entity().downgrade();
        Some(
            Popover::new(
                "header-issue-card",
                self.header.issue_open,
                trigger,
                move |_, _| card,
                move |open, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.header.issue_open = open;
                        cx.notify();
                    });
                },
            )
            .align(PopoverAlign::Start)
            .width(320.0)
            .padding(12.0)
            .into_any_element(),
        )
    }
}

fn card(issue: &TaskIssue, state: gpui::Hsla, cx: &mut Context<ConversationView>) -> AnyElement {
    let colors = cx.theme().colors.clone();
    let url = issue.url.clone();
    let hub_url = issue.url.clone();
    div()
        .debug_selector(|| "header-issue-card".into())
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("{} #{}", issue.repository, issue.number)),
                )
                .child(
                    div()
                        .flex_none()
                        .rounded_full()
                        .bg(state.opacity(0.12))
                        .px(px(8.0))
                        .py(px(1.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(state)
                        .child(cx.t(if issue.open {
                            "issues.open"
                        } else {
                            "issues.closed"
                        })),
                ),
        )
        .child(
            div()
                .text_size(px(13.5))
                .line_height(px(19.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(issue.title.clone()),
        )
        .child(
            div()
                .mt(px(2.0))
                .flex()
                .gap(px(6.0))
                .child(
                    Button::new("header-issue-github")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_click(move |_, _, cx| cx.open_url(&url))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(Icon::new("external-link").size(12.0))
                                .child(cx.t("issues.openOnGitHub")),
                        ),
                )
                .child(
                    Button::new("header-issue-hub")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.header.issue_open = false;
                            cx.emit(ConversationEvent::OpenIssue(hub_url.clone()));
                        }))
                        .child(cx.t("issues.seeInHub")),
                ),
        )
        .into_any_element()
}
