//! The tasks an agent's answer reports, drawn by DCC from what it keeps (no
//! model writes it), each as the mockup's work card: the agent's face,
//! the task, "pronto" / "trabalhando" / "falhou", the lines it changed and
//! how long it ran, its files and its delivery (`room_change_card`), and a
//! foot with its project and "Abrir tarefa". The head opens the task too.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::room::{RoomEvent, TeamRoom};
use super::room_family::{Tone, Work, chip, work_card};
use crate::agent::{Mood, MoodAvatarView};
use crate::data::task_reports::{ReportState, TaskReport, duration_label};
use crate::data::team_room::RoomLine;
use crate::i18n::{Args, Translate};
use crate::project::ProviderIcon;
use crate::theme::ActiveTheme;
use crate::theme::tailwind as tw;
use crate::ui::{Button, ButtonSize, ButtonVariant, tabular_nums};

impl TeamRoom {
    /// The report of the tasks `line` answers, if it answers any we know.
    pub(super) fn report_card(
        &self,
        index: usize,
        line: &RoomLine,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sidebar = self.sidebar.read(cx);
        // Only the tasks this answer is the last to report: the report is
        // where the task stands now, the same under any answer.
        let model = self.list.model();
        let tasks: Vec<TaskReport> = line
            .tasks
            .iter()
            .filter(|id| model.reports.get(*id).is_none_or(|last| *last == line.key))
            .filter_map(|id| sidebar.task_report(id).cloned())
            .collect();
        if tasks.is_empty() {
            return None;
        }
        let agents = self.team(cx).to_vec();
        let places: Vec<(Option<AnyElement>, SharedString)> = tasks
            .iter()
            .map(|task| {
                let project = task
                    .task_id
                    .as_deref()
                    .map(|id| self.project_name(id, cx))
                    .unwrap_or_default();
                match task
                    .task_id
                    .as_deref()
                    .and_then(|id| self.task_machine(id, &project, cx))
                {
                    Some((line, foot)) => (Some(line), foot),
                    None => (None, super::room_family::place_text(&project, cx)),
                }
            })
            .collect();
        let colors = cx.theme().colors.clone();
        let green = tw::EMERALD_600.hsla();
        let red = tw::ROSE_600.hsla();
        let cards: Vec<AnyElement> = tasks
            .iter()
            .zip(places)
            .enumerate()
            .map(|(row, (task, (sub, place)))| {
                let agent = task
                    .agent_id
                    .as_deref()
                    .and_then(|id| agents.iter().find(|agent| agent.id == id));
                let changed = task.files > 0 || task.additions + task.deletions > 0;
                let face = match agent {
                    Some(agent) => MoodAvatarView::new(
                        SharedString::from(format!("room-report-face-{index}-{row}")),
                        &agent.avatar,
                        mood(task.state),
                        24.0,
                    )
                    .into_any_element(),
                    None => ProviderIcon::new(&task.provider_id)
                        .size(18.0)
                        .into_any_element(),
                };
                let (chip_key, tone) = chip_of(task.state);
                // "+14 −3 · 2 arquivos · 6 min", or the time alone.
                let totals = div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(11.5))
                    .font_features(tabular_nums())
                    .text_color(colors.muted_foreground)
                    .when(changed, |totals| {
                        totals
                            .child(
                                div()
                                    .text_color(green)
                                    .child(format!("+{}", task.additions)),
                            )
                            .child(div().text_color(red).child(format!("−{}", task.deletions)))
                            .child(
                                cx.t_with("agents.report.files", &Args::count(task.files as i64)),
                            )
                    })
                    .children(task.seconds.map(|seconds| {
                        if changed {
                            format!("· {}", duration_label(seconds))
                        } else {
                            duration_label(seconds)
                        }
                    }));
                let mut body = vec![totals.into_any_element()];
                body.extend(self.task_answer(index, row, task, &line.text, changed, window, cx));
                body.extend(
                    changed
                        .then(|| self.change_block(index, row, task, cx))
                        .flatten(),
                );
                let open = task.task_id.clone().map(|task_id| {
                    let action = task_id.clone();
                    (
                        SharedString::from(format!("room-report-{index}-{row}")),
                        Box::new(cx.listener(move |_, _: &gpui::ClickEvent, _, cx| {
                            cx.emit(RoomEvent::OpenTask(task_id.clone()))
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>,
                        action,
                    )
                });
                let actions = open
                    .as_ref()
                    .map(|(_, _, task_id)| {
                        let task_id = task_id.clone();
                        Button::new(SharedString::from(format!(
                            "room-report-open-{index}-{row}"
                        )))
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(RoomEvent::OpenTask(task_id.clone()))
                        }))
                        .child(cx.t("agents.room.task.openTask"))
                        .into_any_element()
                    })
                    .into_iter()
                    .collect();
                work_card(
                    Work {
                        id: SharedString::from(format!("room-report-card-{index}-{row}")),
                        face,
                        title: task.title.clone().into(),
                        sub,
                        chip: Some(chip(cx.t(chip_key), tone, cx)),
                        body,
                        place,
                        actions,
                        open: open.map(|(name, click, _)| (name, click)),
                    },
                    cx,
                )
                .into_any_element()
            })
            .collect();
        Some(
            div()
                .debug_selector(move || format!("room-report-{index}"))
                .mt(px(6.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(cards)
                .into_any_element(),
        )
    }
}

/// The face's mood for where the task stands.
fn mood(state: ReportState) -> Mood {
    match state {
        ReportState::Working => Mood::Working,
        ReportState::Failed => Mood::NeedsYou,
        ReportState::TurnEnded | ReportState::Closed => Mood::Done,
    }
}

/// The card's chip: "trabalhando", "pronto", "falhou".
fn chip_of(state: ReportState) -> (&'static str, Tone) {
    match state {
        ReportState::Working => ("agents.room.task.working", Tone::Run),
        ReportState::Failed => ("agents.room.task.failed", Tone::Bad),
        ReportState::TurnEnded | ReportState::Closed => ("agents.room.task.done", Tone::Ok),
    }
}
