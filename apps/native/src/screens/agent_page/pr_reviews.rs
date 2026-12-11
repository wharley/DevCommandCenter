//! The reviewer's pull request reviews in "Trabalho recente" (beside its
//! tasks, as one activity list): a dot for how it went, the title and
//! `repository#number`, when; a click opens the hub on that pull request's
//! code tab.

use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*};

use super::profile::recent_row;
use super::{AgentPage, AgentPageEvent};
use crate::data::pr_review_jobs::JobStatus;
use crate::i18n::Translate;
use crate::screens::sidebar::AgentPageData;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;

impl AgentPage {
    /// Each review with when it moved last (RFC 3339), for the list's order.
    pub(super) fn pr_review_rows(
        &self,
        data: &AgentPageData,
        english: bool,
        now_ms: i64,
        cx: &mut Context<Self>,
    ) -> Vec<(String, AnyElement)> {
        let colors = cx.theme().colors.clone();
        data.pr_reviews
            .iter()
            .enumerate()
            .map(|(index, job)| {
                let dot = match job.status {
                    JobStatus::Running => colors.info,
                    JobStatus::Failed => colors.destructive,
                    JobStatus::Done => tw::EMERALD_600.hsla(),
                };
                let at = job
                    .finished_at
                    .clone()
                    .or_else(|| job.started_at.clone())
                    .unwrap_or_default();
                let when = if job.status == JobStatus::Running {
                    cx.t("agents.profile.now").to_string()
                } else {
                    crate::data::pr_hub::relative_date(Some(at.as_str()), now_ms, english)
                };
                let pr_id = job.pr_id.clone();
                let name = div()
                    .when(job.unread(), |name| name.font_weight(FontWeight::MEDIUM))
                    .child(job.title.clone());
                let row = recent_row(
                    SharedString::from(format!("agent-pr-review-{index}")),
                    dot,
                    name.into_any_element(),
                    Some(job.label.clone()),
                    when,
                    cx,
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(AgentPageEvent::OpenPullRequest(pr_id.clone()))
                }))
                .into_any_element();
                (at, row)
            })
            .collect()
    }
}
