//! A task started from an issue, before its first message: the strip above
//! the field ("Issue #142 · title / Vai junto: descrição, rótulos e os
//! últimos 12 comentários", ✕), the draft "Resolva a issue #142." once, and
//! the issue's text as the first turn's instructions unless the strip was
//! closed. Nothing of it is sent before the person sends.

use std::collections::HashSet;

use dcc_core::domain::issue_task::COMMENTS_KEPT;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use super::Composer;
use crate::data::issue_hub::{self, TaskIssue};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

/// The task's issue while it has no conversation, and the tasks whose strip
/// was closed or whose draft was already put in the field.
#[derive(Default)]
pub(crate) struct IssueStrip {
    /// The workspace it was read for, and what came.
    pub(crate) issue: Option<(String, Option<TaskIssue>)>,
    closed: HashSet<String>,
    seeded: HashSet<String>,
}

impl Composer {
    /// The session changed: a task about to start reads its issue (one
    /// row of the database), once per task.
    pub(super) fn sync_issue(&mut self, cx: &mut Context<Self>) {
        let task = match (&self.session.session_id, &self.session.start) {
            (None, Some(start)) => start.workspace_id.clone(),
            _ => {
                self.issue_strip.issue = None;
                return;
            }
        };
        if self
            .issue_strip
            .issue
            .as_ref()
            .is_some_and(|(at, _)| *at == task)
        {
            return;
        }
        self.issue_strip.issue = Some((task.clone(), None));
        if cfg!(test) {
            return;
        }
        let db = crate::data::loader::database_path();
        let workspace = task.clone();
        cx.spawn(async move |this, cx| {
            let issue = cx
                .background_executor()
                .spawn(async move { issue_hub::task_issue(&db, &workspace) })
                .await;
            let _ = this.update(cx, |composer, cx| composer.issue_read(task, issue, cx));
        })
        .detach();
    }

    pub(super) fn issue_read(
        &mut self,
        task: String,
        issue: Option<TaskIssue>,
        cx: &mut Context<Self>,
    ) {
        let still = self
            .issue_strip
            .issue
            .as_ref()
            .is_some_and(|(at, _)| *at == task);
        if !still {
            return;
        }
        // The first time the task shows: the draft, when the field is empty.
        if let Some(issue) = &issue
            && self.issue_strip.seeded.insert(task.clone())
            && self.prompt(cx).trim().is_empty()
        {
            let draft = cx
                .t_with(
                    "issues.draft",
                    &Args::default().with("number", issue.number.to_string()),
                )
                .to_string();
            let parts = super::prompt::parts_of(&draft);
            self.input
                .update(cx, |input, cx| input.set_parts(parts, cx));
        }
        self.issue_strip.issue = Some((task, issue));
        cx.notify();
    }

    /// The issue that goes with the first message, unless its strip was
    /// closed.
    pub(super) fn issue_going(&self) -> Option<&TaskIssue> {
        let (task, issue) = self.issue_strip.issue.as_ref()?;
        if self.issue_strip.closed.contains(task) {
            return None;
        }
        issue.as_ref()
    }
}

/// "Issue #142 · title" over "Vai junto: …", and ✕.
pub(super) fn issue_strip(composer: &Composer, cx: &mut Context<Composer>) -> Option<AnyElement> {
    let issue = composer.issue_going()?;
    let colors = cx.theme().colors.clone();
    let number = issue.number;
    Some(
        div()
            .debug_selector(|| "composer-issue-strip".into())
            .flex()
            .items_center()
            .gap(px(10.0))
            .mb(px(8.0))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(colors.accent_calm.opacity(0.35))
            .bg(colors.accent_calm.opacity(0.06))
            .child(Icon::new("circle-dot").size(14.0).color(colors.accent_calm))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .gap(px(4.0))
                            .text_size(px(12.0))
                            .child(
                                div()
                                    .flex_none()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.accent_calm)
                                    .child(format!("Issue #{number}")),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(colors.muted_foreground)
                                    .child("·"),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(colors.foreground)
                                    .child(issue.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(1.0))
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(colors.muted_foreground)
                            .child(
                                cx.t_with("issues.goesAlong", &Args::count(COMMENTS_KEPT as i64)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("composer-issue-clear")
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_color(colors.muted_foreground)
                    .hover(|style| style.text_color(colors.foreground))
                    .on_click(cx.listener(|composer, _, _, cx| {
                        if let Some((task, _)) = &composer.issue_strip.issue {
                            composer.issue_strip.closed.insert(task.clone());
                        }
                        cx.notify();
                    }))
                    .child(Icon::new("x").size(12.0)),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::ComposerSession;
    use super::super::tests::open;
    use crate::data::conversation::ThreadStart;
    use crate::data::issue_hub::TaskIssue;

    fn starting(task: &str) -> ComposerSession {
        ComposerSession {
            task_id: Some(task.into()),
            start: Some(ThreadStart {
                workspace_id: task.into(),
                project_id: "p1".into(),
                additional_workspace_ids: Vec::new(),
                name: Some("Frete grátis".into()),
                auto_named: false,
            }),
            ..ComposerSession::default()
        }
    }

    fn issue() -> TaskIssue {
        TaskIssue {
            url: "https://github.com/acme/loja-api/issues/142".into(),
            number: 142,
            repository: "acme/loja-api".into(),
            title: "Frete grátis".into(),
            open: true,
            context: "This task works on GitHub issue #142".into(),
        }
    }

    #[gpui::test]
    fn the_draft_comes_once_and_the_strip_can_be_closed(cx: &mut TestAppContext) {
        let (composer, cx) = open(cx);
        composer.update(cx, |composer, cx| {
            composer.set_session(starting("w1"), cx);
            composer.issue_read("w1".into(), Some(issue()), cx);
            assert_eq!(composer.input.read(cx).text(), "Resolva a issue #142.");
            assert!(composer.issue_going().is_some());
            // Read again (the task shown again): the field is left alone.
            composer
                .input
                .update(cx, |input, cx| input.set_text("outra coisa", cx));
            composer.issue_strip.issue = Some(("w1".into(), None));
            composer.issue_read("w1".into(), Some(issue()), cx);
            assert_eq!(composer.input.read(cx).text(), "outra coisa");
            // ✕: the issue no longer goes with the first message.
            composer.issue_strip.closed.insert("w1".into());
            assert!(composer.issue_going().is_none());
            // Another task's late answer changes nothing here.
            composer.issue_read("w2".into(), Some(issue()), cx);
            assert!(composer.issue_going().is_none());
        });
    }
}
