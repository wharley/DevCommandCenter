//! "Atividade" in the agent's panel (Synara's Activity view): what wakes it
//! (its triggers on and its routines), then its tasks and, for the
//! Reviewer, its pull request reviews, newest first, in "Esta semana" and
//! "Antigas" — five each, "Mostrar mais" ten more. A row opens what it is.

use chrono::{DateTime, Duration, Utc};
use gpui::{AnyElement, Context, Hsla, SharedString, div, prelude::*, px};

use super::agent_info::{info_card, info_icon, info_row};
use super::{AgentPage, AgentPageEvent};
use crate::data::agent_triggers::{AgentTriggers, Trigger};
use crate::data::agents::{AgentRecord, AgentState, REVIEWER_PRESET};
use crate::data::pr_review_jobs::JobStatus;
use crate::data::routines::{Routines, schedule_label};
use crate::i18n::{I18n, Locale, Translate};
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;

const FIRST: usize = 5;
const MORE: usize = 10;

/// What a row opens.
#[derive(Clone)]
enum Open {
    Session { task_id: String, session_id: String },
    PullRequest(String),
}

/// One line of its work, before it is drawn.
struct Entry {
    /// When it moved last (RFC 3339), for the order and the week.
    at: String,
    id: SharedString,
    title: SharedString,
    sub: SharedString,
    tone: Option<Hsla>,
    when: String,
    unread: bool,
    open: Open,
}

/// Whether `at` is within the last seven days.
pub(super) fn this_week(at: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(at)
        .map(|at| now.signed_duration_since(at.with_timezone(&Utc)) <= Duration::days(7))
        .unwrap_or(true)
}

impl AgentPage {
    fn entries(&self, agent: &AgentRecord, cx: &mut Context<Self>) -> Vec<Entry> {
        let Some(data) = self.sidebar.read(cx).agent_page(&agent.id) else {
            return Vec::new();
        };
        let colors = cx.theme().colors.clone();
        let english = cx.global::<I18n>().locale() == Locale::En;
        let now_ms = Utc::now().timestamp_millis();
        let home = dcc_core::domain::agent_conversation::home_project_id(&agent.id);
        let mut entries: Vec<Entry> = data
            .agent
            .sessions
            .iter()
            .zip(&data.unread)
            // Its own conversation is beside the panel.
            .filter(|(session, _)| session.project_id != home)
            .enumerate()
            .map(|(index, (session, unread))| {
                let title = data
                    .task_names
                    .get(&session.workspace_id)
                    .cloned()
                    .or_else(|| session.title.clone())
                    .unwrap_or_else(|| session.session_id.clone());
                let (state, tone) = match session.state {
                    AgentState::Working => ("agents.info.state.working", Some(colors.info)),
                    AgentState::NeedsYou => {
                        ("agents.info.state.needsYou", Some(tw::AMBER_500.hsla()))
                    }
                    AgentState::Done => ("agents.info.state.done", Some(tw::EMERALD_600.hsla())),
                    _ => ("agents.info.state.idle", None),
                };
                let sub = match data.project_labels.get(&session.project_id) {
                    Some(project) => format!("{} · {project}", cx.t(state)),
                    None => cx.t(state).to_string(),
                };
                let when = if session.state == AgentState::Working {
                    cx.t("agents.profile.now").to_string()
                } else {
                    crate::data::pr_hub::relative_date(
                        Some(session.updated_at.as_str()),
                        now_ms,
                        english,
                    )
                };
                Entry {
                    at: session.updated_at.clone(),
                    id: SharedString::from(format!("agent-session-{index}")),
                    title: SharedString::from(title),
                    sub: SharedString::from(sub),
                    tone,
                    when,
                    unread: *unread,
                    open: Open::Session {
                        task_id: session.workspace_id.clone(),
                        session_id: session.session_id.clone(),
                    },
                }
            })
            .collect();
        entries.extend(data.pr_reviews.iter().enumerate().map(|(index, job)| {
            let (state, tone) = match job.status {
                JobStatus::Running => ("agents.info.review.running", Some(colors.info)),
                JobStatus::Failed => ("agents.info.review.failed", Some(colors.destructive)),
                JobStatus::Done => ("agents.info.review.done", Some(tw::EMERALD_600.hsla())),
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
            Entry {
                at,
                id: SharedString::from(format!("agent-pr-review-{index}")),
                title: SharedString::from(job.title.clone()),
                sub: SharedString::from(format!("{} · {}", cx.t(state), job.label)),
                tone,
                when,
                unread: job.unread(),
                open: Open::PullRequest(job.pr_id.clone()),
            }
        }));
        entries.sort_by(|a, b| b.at.cmp(&a.at));
        entries
    }

    fn entry_row(&self, entry: Entry, cx: &mut Context<Self>) -> AnyElement {
        let icon = match entry.open {
            Open::Session { .. } => "square-pen",
            Open::PullRequest(_) => "git-pull-request",
        };
        let open = entry.open.clone();
        info_row(
            entry.id,
            info_icon(icon, cx),
            entry.title,
            Some((entry.sub, entry.tone)),
            Some(entry.when),
            entry.unread,
            cx,
        )
        .on_click(cx.listener(move |_, _, _, cx| match &open {
            Open::Session {
                task_id,
                session_id,
            } => cx.emit(AgentPageEvent::OpenSession {
                task_id: task_id.clone(),
                session_id: session_id.clone(),
            }),
            Open::PullRequest(pr_id) => cx.emit(AgentPageEvent::OpenPullRequest(pr_id.clone())),
        }))
        .into_any_element()
    }

    /// "Gatilhos, rotinas e vigias": the triggers on and its routines (a
    /// click opens them in its sheet), then what it asked DCC to watch.
    fn wakes_card(&self, agent: &AgentRecord, cx: &mut Context<Self>) -> Option<AnyElement> {
        let reviewer = agent.preset.as_deref() == Some(REVIEWER_PRESET);
        let english = cx.global::<I18n>().locale() == Locale::En;
        let triggers: Vec<Trigger> = cx
            .try_global::<AgentTriggers>()
            .map(|triggers| {
                Trigger::ALL
                    .into_iter()
                    .filter(|trigger| reviewer || !trigger.reviewer_only())
                    .filter(|trigger| triggers.is_on(&agent.id, *trigger))
                    .collect()
            })
            .unwrap_or_default();
        let routines: Vec<(String, String, bool)> = cx
            .try_global::<Routines>()
            .map(|routines| {
                routines
                    .of(&agent.id)
                    .filter(|routine| !routine.proposed)
                    .map(|routine| {
                        (
                            routine.prompt.lines().next().unwrap_or("").to_string(),
                            schedule_label(routine, english),
                            routine.enabled,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let watches = self.watch_rows(&agent.id, cx);
        if triggers.is_empty() && routines.is_empty() && watches.is_empty() {
            return None;
        }
        let agent_id = agent.id.clone();
        let mut rows: Vec<AnyElement> = triggers
            .into_iter()
            .enumerate()
            .map(|(index, trigger)| {
                let id = agent_id.clone();
                info_row(
                    SharedString::from(format!("agent-info-trigger-{index}")),
                    info_icon("zap", cx),
                    cx.t(&format!("agents.triggers.{}.title", trigger.id())),
                    Some((cx.t("agents.info.trigger"), None)),
                    None,
                    false,
                    cx,
                )
                .on_click(cx.listener(move |page, _, window, cx| {
                    page.open_sheet_on(
                        id.clone(),
                        super::agent_sheet::SheetView::Triggers,
                        window,
                        cx,
                    )
                }))
                .into_any_element()
            })
            .collect();
        rows.extend(
            routines
                .into_iter()
                .enumerate()
                .map(|(index, (prompt, when, on))| {
                    let id = agent_id.clone();
                    let when = if on {
                        when
                    } else {
                        cx.t("agents.info.routineOff").to_string()
                    };
                    info_row(
                        SharedString::from(format!("agent-info-routine-{index}")),
                        info_icon("refresh-cw", cx),
                        SharedString::from(prompt),
                        Some((SharedString::from(when), None)),
                        None,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |page, _, window, cx| {
                        page.open_sheet_on(
                            id.clone(),
                            super::agent_sheet::SheetView::Routines,
                            window,
                            cx,
                        )
                    }))
                    .into_any_element()
                }),
        );
        rows.extend(watches);
        Some(info_card(
            "agent-info-wakes",
            cx.t("agents.info.wakes"),
            rows,
            None,
            cx,
        ))
    }

    /// A card of work with "Mostrar mais" while there is more.
    fn work_card(
        &self,
        which: usize,
        selector: &'static str,
        title: SharedString,
        entries: Vec<Entry>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if entries.is_empty() {
            return None;
        }
        let shown = FIRST + self.info.shown[which];
        let total = entries.len();
        let rows: Vec<AnyElement> = entries
            .into_iter()
            .take(shown)
            .map(|entry| self.entry_row(entry, cx))
            .collect();
        let colors = cx.theme().colors.clone();
        let more = (total > shown).then(|| {
            div()
                .id(SharedString::from(format!("{selector}-more")))
                .debug_selector(move || format!("{selector}-more"))
                .px(px(8.0))
                .py(px(6.0))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .cursor_pointer()
                .hover(|more| more.text_color(colors.foreground))
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.info.shown[which] += MORE;
                    cx.notify();
                }))
                .child(cx.t("agents.info.more"))
                .into_any_element()
        });
        Some(info_card(selector, title, rows, more, cx))
    }

    pub(super) fn activity_view(
        &mut self,
        agent: &AgentRecord,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wakes = self.wakes_card(agent, cx);
        let now = Utc::now();
        let (week, older): (Vec<Entry>, Vec<Entry>) = self
            .entries(agent, cx)
            .into_iter()
            .partition(|entry| this_week(&entry.at, now));
        let week = self.work_card(0, "agent-info-week", cx.t("agents.info.week"), week, cx);
        let older = self.work_card(1, "agent-info-older", cx.t("agents.info.older"), older, cx);
        let colors = cx.theme().colors.clone();
        let empty = (wakes.is_none() && week.is_none() && older.is_none()).then(|| {
            div()
                .debug_selector(|| "agent-info-empty".into())
                .py(px(24.0))
                .text_center()
                .text_size(px(12.0))
                .text_color(colors.muted_foreground)
                .child(cx.t("agents.info.empty"))
        });
        div()
            .debug_selector(|| "agent-info-activity".into())
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(wakes)
            .children(week)
            .children(older)
            .children(empty)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_week_is_the_last_seven_days() {
        let now = DateTime::parse_from_rfc3339("2026-12-11T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert!(this_week("2026-12-05T12:00:00Z", now));
        assert!(!this_week("2026-12-03T12:00:00Z", now));
        // An unreadable date stays in sight.
        assert!(this_week("", now));
    }
}
