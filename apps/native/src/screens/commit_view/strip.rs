//! The strip under the header: the question before a cherry-pick or a
//! revert, then what happened, in the same place: a new commit, conflicts
//! (with the agent, the resolver or abort), a refusal and why, nothing to
//! apply; or the name of a branch to create here.

use dcc_core::domain::git_history::{CommitAction, CommitActionOutcome, RefusedReason};
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};

use super::actions::short;
use super::header::button;
use super::{CommitView, CommitViewEvent, Strip};
use crate::i18n::{Args, Translate};
use crate::theme::{ActiveTheme, StateTone};
use crate::ui::spinner;

fn verb(action: CommitAction) -> &'static str {
    match action {
        CommitAction::CherryPick => "cherryPick",
        CommitAction::Revert => "revert",
    }
}

/// A strip in `tone`: the bold start, the rest, then its buttons.
fn frame(
    tone: StateTone,
    lead: SharedString,
    rest: Option<SharedString>,
    buttons: Vec<AnyElement>,
    cx: &mut Context<CommitView>,
) -> AnyElement {
    let theme = cx.theme();
    let color = tone.text(theme);
    let foreground = theme.colors.foreground;
    div()
        .id("commit-strip")
        .debug_selector(|| "commit-strip".into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(10.0))
        .mx(px(18.0))
        .mt(px(10.0))
        .px(px(12.0))
        .py(px(9.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(color.opacity(0.4))
        .bg(color.opacity(0.1))
        .text_color(color)
        .text_size(px(12.0))
        .child(
            div().flex_1().min_w_0().child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_color(foreground)
                            .font_weight(FontWeight::MEDIUM)
                            .child(lead),
                    )
                    .children(rest.map(|rest| div().child(rest))),
            ),
        )
        .children(buttons)
        .into_any_element()
}

pub(super) fn strip(view: &mut CommitView, cx: &mut Context<CommitView>) -> Option<AnyElement> {
    let sha = short(&view.sha);
    let count = view.detail().map_or(0, |d| d.files.len()) as i64;
    let args = || Args::count(count).with("sha", sha.clone());
    let element = match view.strip.as_ref()? {
        Strip::Confirm(action) => {
            let key = verb(*action);
            let mut confirm = button(
                "commit-strip-confirm",
                None,
                cx.t(&format!("commitView.{key}Confirm")),
                true,
                cx,
            )
            .on_click(cx.listener(|view, _, _, cx| view.confirm(cx)))
            .child(div().text_size(px(10.5)).opacity(0.8).child("⌘↩"));
            if *action == CommitAction::Revert {
                confirm = confirm.debug_selector(|| "commit-strip-revert".into());
            }
            let cancel = button(
                "commit-strip-cancel",
                None,
                cx.t("commitView.cancel"),
                false,
                cx,
            )
            .on_click(cx.listener(|view, _, window, cx| view.back(window, cx)));
            frame(
                StateTone::NeedsYou,
                cx.t_with(&format!("commitView.{key}Question"), &args()),
                Some(cx.t_with(&format!("commitView.{key}Explain"), &args())),
                vec![confirm.into_any_element(), cancel.into_any_element()],
                cx,
            )
        }
        Strip::Running(action) => {
            let lead = cx.t(&format!("commitView.{}Running", verb(*action)));
            let colors = cx.theme().colors.clone();
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.0))
                .mx(px(18.0))
                .mt(px(10.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(colors.border)
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(spinner("commit-strip-running", 13.0))
                .child(lead)
                .into_any_element()
        }
        Strip::Outcome(action, outcome) => {
            let key = verb(*action);
            match outcome.clone() {
                CommitActionOutcome::Landed { sha: created } => {
                    let open = button(
                        "commit-strip-open",
                        None,
                        cx.t("commitView.openCommit"),
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.open_created(cx)));
                    frame(
                        StateTone::Done,
                        cx.t(&format!("commitView.{key}Done")),
                        Some(cx.t_with(
                            "commitView.created",
                            &Args::default().with("sha", short(&created)),
                        )),
                        vec![open.into_any_element()],
                        cx,
                    )
                }
                CommitActionOutcome::Conflicted { files } => {
                    let action = *action;
                    let finish = button(
                        "commit-strip-finish",
                        None,
                        cx.t("commitView.finish"),
                        true,
                        cx,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| view.finish(action, cx)));
                    let to_agent = files.clone();
                    let resolve = button(
                        "commit-strip-resolve",
                        Some("sparkles"),
                        cx.t("commitView.resolveWithAgent"),
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.resolve_with_agent(action, &to_agent, cx)
                    }));
                    let first = files.first().cloned();
                    let open = button(
                        "commit-strip-conflicts",
                        None,
                        cx.t("commitView.openConflicts"),
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(path) = first.clone() {
                            view.open_conflict(path, cx)
                        }
                    }));
                    let failed = StateTone::Failed.text(cx.theme());
                    let abort = button(
                        "commit-strip-abort",
                        None,
                        cx.t("commitView.abort"),
                        false,
                        cx,
                    )
                    .text_color(failed)
                    .on_click(cx.listener(move |view, _, _, cx| view.abort(action, cx)));
                    frame(
                        StateTone::Failed,
                        cx.t_with("commitView.conflicts", &Args::count(files.len() as i64)),
                        Some(cx.t_with(&format!("commitView.{key}ConflictsDetail"), &args())),
                        vec![
                            finish.into_any_element(),
                            resolve.into_any_element(),
                            open.into_any_element(),
                            abort.into_any_element(),
                        ],
                        cx,
                    )
                }
                CommitActionOutcome::Refused { reason } => {
                    let lead = cx.t(&format!("commitView.{key}Refused"));
                    match reason {
                        RefusedReason::DirtyTree => {
                            let show = button(
                                "commit-strip-changes",
                                None,
                                cx.t("commitView.showChanges"),
                                false,
                                cx,
                            )
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(CommitViewEvent::ShowChanges)),
                            );
                            let rest = cx
                                .t_with("commitView.dirty", &Args::count(view.dirty.max(1) as i64));
                            frame(
                                StateTone::NeedsYou,
                                lead,
                                Some(rest),
                                vec![show.into_any_element()],
                                cx,
                            )
                        }
                        RefusedReason::OperationInProgress => {
                            let open = button(
                                "commit-strip-changes",
                                None,
                                cx.t("commitView.showChanges"),
                                false,
                                cx,
                            )
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(CommitViewEvent::ShowChanges)),
                            );
                            let rest = cx.t("commitView.underWay");
                            frame(
                                StateTone::NeedsYou,
                                lead,
                                Some(rest),
                                vec![open.into_any_element()],
                                cx,
                            )
                        }
                        RefusedReason::MergeCommit => {
                            let rest = cx.t("commitView.mergeCommit");
                            frame(StateTone::NeedsYou, lead, Some(rest), Vec::new(), cx)
                        }
                    }
                }
                CommitActionOutcome::Empty => frame(
                    StateTone::Quiet,
                    cx.t("commitView.nothingLead"),
                    Some(cx.t_with("commitView.nothing", &args())),
                    Vec::new(),
                    cx,
                ),
            }
        }
        Strip::Failed(error) => {
            let error: SharedString = error.clone().into();
            frame(
                StateTone::Failed,
                cx.t("commitView.actionFailed"),
                Some(error),
                Vec::new(),
                cx,
            )
        }
        Strip::Branch(input) => {
            let input = input.clone();
            let colors = cx.theme().colors.clone();
            let create = button(
                "commit-strip-branch",
                None,
                cx.t("commitView.create"),
                true,
                cx,
            )
            .on_click(cx.listener(|view, _, _, cx| view.confirm(cx)));
            let cancel = button(
                "commit-strip-cancel",
                None,
                cx.t("commitView.cancel"),
                false,
                cx,
            )
            .on_click(cx.listener(|view, _, window, cx| view.back(window, cx)));
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.0))
                .mx(px(18.0))
                .mt(px(10.0))
                .px(px(12.0))
                .py(px(7.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(colors.border)
                .text_size(px(12.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground)
                        .child(cx.t_with(
                            "commitView.branchAt",
                            &Args::default().with("sha", sha.clone()),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .h(px(26.0))
                        .items_center()
                        .px(px(8.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.card)
                        .child(input),
                )
                .child(create)
                .child(cancel)
                .into_any_element()
        }
    };
    Some(element)
}
