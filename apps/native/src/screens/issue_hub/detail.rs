//! The picked issue on the right: "repo #N", "Aberta" and "Abrir no
//! GitHub" on top; the title, who opened it, its labels, the description
//! and the last comments; and the card that starts its task (or opens the
//! one it has). An issue outside the projects says so, with "Abrir projeto…".

use dcc_core::domain::issue_task::{self, IssueDetail};
use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, px};

use super::IssueHub;
use super::list::label_chip;
use crate::data::issue_hub::{Elsewhere, IssueItem};
use crate::data::pr_hub::relative_date;
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::markdown::{MarkdownStyle, render_markdown};
use crate::theme::color::mix_srgb;
use crate::theme::tailwind as tw;
use crate::theme::{ActiveTheme, Appearance};
use crate::ui::{Button, ButtonSize, ButtonVariant, Icon, command_key, spinner};

/// Under this, the detail's sides lose their room.
const TIGHT: f32 = 620.0 + 350.0;

impl IssueHub {
    pub(super) fn detail_column(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(item) = self.selected_item(cx) {
            return self.issue_detail(&item, window, cx);
        }
        if let Some(issue) = self.selected_elsewhere(cx) {
            return self.elsewhere_detail(&issue, cx);
        }
        let colors = cx.theme().colors.clone();
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_size(px(13.0))
            .text_color(colors.muted_foreground)
            .child(cx.t("issues.selectPrompt"))
            .into_any_element()
    }

    fn pad(&self) -> f32 {
        if self.width.get() < TIGHT { 16.0 } else { 28.0 }
    }

    /// "Voltar" (narrow), "repo #N", "Aberta", and "Abrir no GitHub".
    fn detail_header(
        &self,
        repository: &str,
        number: u32,
        url: &str,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let dark = cx.theme().appearance == Appearance::Dark;
        let green = if dark { tw::GREEN_400 } else { tw::GREEN_700 }.hsla();
        let url = url.to_string();
        div()
            .debug_selector(|| "issue-detail-header".into())
            .flex_none()
            .border_b_1()
            .border_color(colors.border.opacity(0.7))
            .px(px(self.pad()))
            .py(px(10.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .when(self.narrow(), |header| {
                header.child(
                    div()
                        .id("issue-back")
                        .debug_selector(|| "issue-back".into())
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(11.0))
                        .text_color(colors.muted_foreground)
                        .cursor_pointer()
                        .on_click(cx.listener(|hub, _, _, cx| {
                            hub.detail_open = false;
                            cx.notify();
                        }))
                        .child(Icon::new("arrow-left").size(14.0))
                        .child(cx.t("review.backToList")),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(colors.muted_foreground)
                    .child(format!("{repository} #{number}")),
            )
            .when(open, |header| {
                header.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .rounded_full()
                        .bg(green.opacity(0.12))
                        .px(px(8.0))
                        .py(px(1.0))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(green)
                        .child(Icon::new("circle-dot").size(11.0).color(green))
                        .child(cx.t("issues.open")),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("issue-open-github")
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Sm)
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(Icon::new("external-link").size(13.0))
                            .child(cx.t("issues.openOnGitHub")),
                    ),
            )
            .into_any_element()
    }

    fn issue_detail(
        &mut self,
        item: &IssueItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let english = cx.global::<I18n>().locale() == Locale::En;
        let now = crate::data::time::now_ms();
        let pad = self.pad();
        let read = self
            .detail
            .as_ref()
            .filter(|(url, _)| *url == item.url)
            .and_then(|(_, read)| read.clone());
        let meta = {
            let mut parts = Vec::new();
            let opened = relative_date(
                read.as_ref()
                    .and_then(|read| read.as_ref().ok())
                    .map(|detail| detail.created_at.as_str()),
                now,
                english,
            );
            let author = item
                .author
                .clone()
                .unwrap_or_else(|| cx.t("pullRequests.unknownAuthor").to_string());
            parts.push(
                cx.t_with(
                    "issues.openedBy",
                    &Args::default().with("author", author).with("age", opened),
                )
                .to_string(),
            );
            if item.assigned_to_me {
                parts.push(cx.t("issues.assignedToYou").to_string());
            }
            if let Some(Ok(detail)) = &read
                && detail.comments_total == 0
            {
                parts.push(cx.t("issues.noComments").to_string());
            } else if let Some(Ok(detail)) = &read {
                parts.push(
                    cx.t_with(
                        "issues.comments",
                        &Args::count(detail.comments_total as i64),
                    )
                    .to_string(),
                );
            }
            parts.join(" · ")
        };
        let body: AnyElement = match &read {
            None => div()
                .debug_selector(|| "issue-detail-loading".into())
                .flex()
                .items_center()
                .gap(px(8.0))
                .py(px(16.0))
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(spinner("issue-detail-spinner", 14.0))
                .child(cx.t("issues.loadingDetail"))
                .into_any_element(),
            Some(Err(error)) => div()
                .debug_selector(|| "issue-detail-error".into())
                .flex()
                .flex_col()
                .gap(px(8.0))
                .py(px(12.0))
                .text_size(px(12.0))
                .text_color(tw::RED_500.hsla())
                .child(error.clone())
                .child(
                    div().child(
                        Button::new("issue-detail-retry")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|hub, _, _, cx| hub.retry_detail(cx)))
                            .child(cx.t("issues.retry")),
                    ),
                )
                .into_any_element(),
            Some(Ok(detail)) => self.issue_body(detail, english, window, cx),
        };
        let footer = self.start_card(item, read.as_ref().is_some_and(|read| read.is_ok()), cx);
        div()
            .debug_selector(|| "issue-detail".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.detail_header(&item.repository, item.number, &item.url, true, cx))
            .child(
                div()
                    .id("issue-detail-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .px(px(pad))
                            .pt(px(18.0))
                            .pb(px(24.0))
                            .max_w(px(760.0))
                            .child(
                                div()
                                    .text_size(px(19.0))
                                    .line_height(px(26.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(item.title.clone()),
                            )
                            .child(
                                div()
                                    .mt(px(6.0))
                                    .text_size(px(12.0))
                                    .text_color(colors.muted_foreground)
                                    .child(meta),
                            )
                            .when(!item.labels.is_empty(), |column| {
                                column.child(
                                    div().mt(px(10.0)).flex().flex_wrap().gap(px(5.0)).children(
                                        item.labels.iter().map(|label| label_chip(label, cx)),
                                    ),
                                )
                            })
                            .child(div().mt(px(16.0)).child(body)),
                    ),
            )
            .child(footer)
            .into_any_element()
    }

    /// The description, then the last comments.
    fn issue_body(
        &self,
        detail: &IssueDetail,
        english: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let now = crate::data::time::now_ms();
        let key = format!("{}-{}", detail.repository, detail.number);
        let description: AnyElement = if detail.body.trim().is_empty() {
            div()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("issues.noDescription"))
                .into_any_element()
        } else {
            let blocks = self.markdown(&format!("body-{key}"), &detail.body);
            render_markdown(
                &blocks,
                MarkdownStyle::card(),
                &format!("issue-body-{key}"),
                window,
                cx,
            )
        };
        let comments: Vec<AnyElement> = detail
            .comments
            .iter()
            .enumerate()
            .map(|(at, comment)| {
                let blocks = self.markdown(&format!("comment-{key}-{at}"), &comment.body);
                let age = relative_date(Some(&comment.created_at), now, english);
                div()
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(colors.border.opacity(0.6))
                    .child(
                        div()
                            .mb(px(4.0))
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(
                                div()
                                    .flex()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colors.foreground)
                                            .child(comment.author.clone()),
                                    )
                                    .child(format!("· {age}")),
                            ),
                    )
                    .child(render_markdown(
                        &blocks,
                        MarkdownStyle::card(),
                        &format!("issue-comment-{key}-{at}"),
                        window,
                        cx,
                    ))
                    .into_any_element()
            })
            .collect();
        let shown = detail.comments.len();
        let total = detail.comments_total as usize;
        div()
            .child(div().text_size(px(13.0)).child(description))
            .when(!comments.is_empty(), |column| {
                column.child(
                    div()
                        .debug_selector(|| "issue-comments".into())
                        .mt(px(22.0))
                        .child(
                            div()
                                .mb(px(4.0))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(colors.muted_foreground)
                                .child(if total > shown {
                                    cx.t_with(
                                        "issues.lastCommentsOf",
                                        &Args::count(shown as i64).with("total", total.to_string()),
                                    )
                                    .to_uppercase()
                                } else {
                                    cx.t("issues.lastComments").to_uppercase()
                                }),
                        )
                        .children(comments),
                )
            })
            .into_any_element()
    }

    /// The card at the bottom: where the task goes and the button that
    /// starts it — or, when the issue has one, "Abrir tarefa" and
    /// "Começar outra".
    fn start_card(&self, item: &IssueItem, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let pad = self.pad();
        let starting = self.starting;
        let branch = issue_task::branch_name(item.number, &item.title);
        let hint = |label: String| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(label)
                .child(div().text_size(px(11.0)).opacity(0.65).child(format!(
                    "{}↵",
                    if command_key() == "Cmd" {
                        "⌘"
                    } else {
                        "Ctrl "
                    }
                )))
                .into_any_element()
        };
        // One line: the branch gives way (truncated) before the rest wraps.
        let where_line = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(6.0))
            .text_size(px(12.0))
            .text_color(colors.muted_foreground)
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(item.repository_name.clone()),
            )
            .child(div().flex_none().child("·"))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.0))
                    .child(Icon::new("shield-check").size(12.0))
                    .child(cx.t("issues.protectedWorktree")),
            )
            .child(div().flex_none().child("·"))
            .child(div().flex_none().child(cx.t("issues.branch")))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .rounded(px(4.0))
                    .bg(colors.muted.opacity(0.8))
                    .px(px(5.0))
                    .font_family(crate::theme::fonts::MONO)
                    .text_size(px(11.0))
                    .text_color(colors.foreground)
                    .child(branch),
            );
        let (note, buttons): (String, AnyElement) = match &item.task_workspace_id {
            Some(task) => {
                let task = task.clone();
                let name = item.task_name.clone().unwrap_or_else(|| item.title.clone());
                (
                    cx.t_with("issues.taskExists", &Args::default().with("name", name))
                        .to_string(),
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            Button::new("issue-start-other")
                                .variant(ButtonVariant::Outline)
                                .disabled(!ready || starting)
                                .on_click(cx.listener(|hub, _, _, cx| hub.start(cx)))
                                .child(if starting {
                                    spinner("issue-starting-other", 13.0).into_any_element()
                                } else {
                                    cx.t("issues.startAnother").into_any_element()
                                }),
                        )
                        .child(
                            Button::new("issue-open-task")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(super::IssueHubEvent::OpenTask(task.clone()))
                                }))
                                .child(hint(cx.t("issues.openTask").to_string())),
                        )
                        .into_any_element(),
                )
            }
            None => (
                cx.t("issues.startNote").to_string(),
                Button::new("issue-start")
                    .disabled(!ready || starting)
                    .on_click(cx.listener(|hub, _, _, cx| hub.start(cx)))
                    .child(if starting {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(spinner("issue-starting", 13.0))
                            .child(cx.t("issues.starting"))
                            .into_any_element()
                    } else {
                        hint(cx.t("issues.start").to_string())
                    })
                    .into_any_element(),
            ),
        };
        div()
            .debug_selector(|| "issue-start-card".into())
            .flex_none()
            .border_t_1()
            .border_color(colors.border.opacity(0.7))
            .bg(mix_srgb(colors.sidebar, 0.4, colors.background))
            .px(px(pad))
            .py(px(14.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(where_line)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .child(note),
                    ),
            )
            .child(buttons)
            .into_any_element()
    }

    /// An assigned issue whose repository is not a project here.
    fn elsewhere_detail(&self, issue: &Elsewhere, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors.clone();
        let pad = self.pad();
        let url = issue.url.clone();
        div()
            .debug_selector(|| "issue-elsewhere-detail".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.detail_header(&issue.repository, issue.number, &issue.url, true, cx))
            .child(
                div()
                    .px(px(pad))
                    .pt(px(18.0))
                    .max_w(px(760.0))
                    .child(
                        div()
                            .text_size(px(19.0))
                            .line_height(px(26.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(issue.title.clone()),
                    )
                    .child(
                        div()
                            .mt(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .rounded(px(10.0))
                            .border_1()
                            .border_color(colors.border.opacity(0.8))
                            .p(px(14.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.muted_foreground)
                                    .child(cx.t("issues.elsewhere.label").to_uppercase()),
                            )
                            .child(div().text_size(px(12.5)).line_height(px(18.0)).child(
                                cx.t_with(
                                    "issues.elsewhere.hint",
                                    &Args::default().with("repository", issue.repository.clone()),
                                ),
                            ))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("issue-open-project")
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.emit(super::IssueHubEvent::OpenProject)
                                            }))
                                            .child(cx.t("issues.elsewhere.openProject")),
                                    )
                                    .child(
                                        Button::new("issue-elsewhere-github")
                                            .variant(ButtonVariant::Outline)
                                            .on_click(move |_, _, cx| cx.open_url(&url))
                                            .child(cx.t("issues.openOnGitHub")),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
