//! A commit from "Histórico" on the stage: the "⎇ <sha>" tab and the
//! commit's own view (`commit_view`), in place of what was there. What the
//! view asks of the window goes out as `StageEvent::Commit`.

use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, Subscription, Window, div, prelude::*, px,
};

use super::view::tab_base;
use super::{Stage, StageEvent};
use crate::screens::commit_view::{CommitView, CommitViewEvent};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

pub(crate) struct StageCommit {
    pub(crate) view: Entity<CommitView>,
    _events: Subscription,
}

impl Stage {
    /// The commit in front; one already open shows the new one.
    pub fn open_commit(
        &mut self,
        root: String,
        sha: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.diff = None;
        self.files = None;
        self.session = None;
        self.diagram = None;
        self.html_block = None;
        self.chat_active = false;
        match &self.commit {
            Some(open) if open.view.read(cx).root == root => {
                // The same task: the same place.
                open.view.update(cx, |view, cx| view.show(sha, cx));
            }
            _ => {
                let endpoint = self.endpoint.clone();
                let task = self.remote_task.clone();
                let view = cx.new(|cx| {
                    let mut view = CommitView::new(root, sha, cx);
                    view.endpoint = endpoint;
                    view.place.task = task;
                    view
                });
                let events = cx.subscribe_in(&view, window, |stage, _, event, window, cx| {
                    match event {
                        CommitViewEvent::Back => stage.show_chat(cx),
                        event => cx.emit(StageEvent::Commit(event.clone())),
                    }
                    let _ = window;
                });
                self.commit = Some(StageCommit {
                    view,
                    _events: events,
                });
            }
        }
        if let Some(open) = &self.commit {
            window.focus(&open.view.focus_handle(cx), cx);
        }
        cx.notify();
    }
}

/// The tab: "⎇ <sha>", the X on hover.
pub(super) fn commit_tab(stage: &Stage, cx: &mut Context<Stage>) -> Option<AnyElement> {
    let open = stage.commit.as_ref()?;
    let colors = cx.theme().colors.clone();
    let foreground = colors.foreground;
    let short: String = open.view.read(cx).sha().chars().take(7).collect();
    Some(
        tab_base("stage-commit-tab", !stage.chat_active, cx)
            .group("stage-commit-tab")
            .px(px(8.0))
            .on_click(cx.listener(|stage, _, window, cx| stage.show_content(window, cx)))
            .child(Icon::new("git-commit-horizontal").size(14.0).stroke(1.8))
            .child(
                div()
                    .font_family(cx.theme().fonts.mono.clone())
                    .child(short),
            )
            .child(
                div()
                    .id("stage-commit-close")
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .p(px(2.0))
                    .text_color(colors.muted_foreground)
                    .invisible()
                    .group_hover("stage-commit-tab", |style| style.visible())
                    .hover(move |style| style.text_color(foreground))
                    .on_click(cx.listener(|stage, _, _, cx| {
                        cx.stop_propagation();
                        stage.close(cx)
                    }))
                    .child(Icon::new("x").size(12.0).stroke(2.0)),
            )
            .into_any_element(),
    )
}

pub(super) fn commit_body(stage: &Stage) -> Option<AnyElement> {
    stage
        .commit
        .as_ref()
        .map(|open| open.view.clone().into_any_element())
}
