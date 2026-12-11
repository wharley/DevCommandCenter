//! The agent card when the agent waits on the person (Orca's "answer in a
//! balloon beside the row", the approved mockup's section 4): hovering its
//! row in the team's column lists what it needs — its question, with the
//! options 1–n and the recommended one ★, answered right there when it is a
//! single decision; an approval or a task waiting, which open where they
//! are — and "Abrir conversa", so the person never leaves the screen to
//! answer.

use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};

use super::AgentPage;
use super::agent_card::{CardHost, agent_of, close};
use super::room::TeamRoom;
use super::room_question_keys::{recommended, shown_label};
use super::room_question_steps::Pick;
use crate::agent::{Mood, MoodAvatarView};
use crate::data::agents::{AgentRecord, AgentState};
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant};
use dcc_core::domain::agent_conversation::home_project_id;

const WIDTH: f32 = 300.0;

/// One thing the agent waits on the person for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Need {
    /// Its question in its conversation: the options are answered here
    /// when it asks one thing only.
    Question {
        request_id: String,
        text: String,
        options: Vec<String>,
        star: Option<usize>,
        single: bool,
    },
    /// A permission it asked for in its conversation.
    Approval { what: String },
    /// A task of it that waits on the person.
    Task {
        task_id: String,
        session_id: String,
        title: String,
    },
}

/// What `agent` waits on the person for: its conversation's question and
/// approval (when the room has read them) and its tasks that wait.
fn needs_of(room: Option<&TeamRoom>, agent: &AgentRecord) -> Vec<Need> {
    let mut needs = Vec::new();
    if let Some(feed) = room.and_then(|room| {
        room.feeds
            .iter()
            .find(|feed| feed.agent_id == agent.id)
            .map(|feed| (room, feed))
    }) {
        let (room, feed) = feed;
        if let Some(request) = feed
            .pending_question()
            .filter(|request| !room.questions.sent.contains(&request.request_id))
            && let Some(first) = request.questions.first()
        {
            needs.push(Need::Question {
                request_id: request.request_id.clone(),
                text: first.question.clone(),
                options: first
                    .options
                    .iter()
                    .map(|option| option.label.clone())
                    .collect(),
                star: recommended(&first.options),
                single: request.questions.len() == 1,
            });
        }
        if let Some(approval) = feed.pending_approval() {
            let what = match approval.detail() {
                Some(detail) => format!("{} · {detail}", approval.tool_name),
                None => approval.tool_name.clone(),
            };
            needs.push(Need::Approval { what });
        }
    }
    let home = home_project_id(&agent.id);
    for session in &agent.sessions {
        if session.project_id != home && session.state == AgentState::NeedsYou {
            needs.push(Need::Task {
                task_id: session.workspace_id.clone(),
                session_id: session.session_id.clone(),
                title: session.title.clone().unwrap_or_default(),
            });
        }
    }
    needs
}

impl TeamRoom {
    /// An option of `agent_id`'s single question picked from its card:
    /// answered and sent at once.
    pub(super) fn quick_answer(
        &mut self,
        agent_id: &str,
        request_id: &str,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agents = self.list.model().agents.clone();
        let focus = self.focus.take();
        let question = self.questions(&agents).into_iter().find(|question| {
            question.agent.id == agent_id && question.request.request_id == request_id
        });
        self.focus = focus;
        let Some(question) = question else {
            return;
        };
        self.pick_answer(&question, 0, Pick::Option(label), window, cx);
        self.send_question(&question, cx);
    }
}

impl AgentPage {
    /// What the agent of the team's row waits on the person for.
    pub(super) fn needs(&self, agent_id: &str, cx: &gpui::App) -> Vec<Need> {
        let Some(agent) = agent_of(&self.sidebar, agent_id, cx) else {
            return Vec::new();
        };
        let room = self.room.as_ref().map(|(room, _)| room.read(cx));
        needs_of(room, &agent)
    }

    fn answer_from_card(
        &mut self,
        agent_id: &str,
        request_id: &str,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((room, _)) = &self.room {
            room.update(cx, |room, cx| {
                room.quick_answer(agent_id, request_id, label, window, cx)
            });
        }
    }
}

/// The card's inside while `agent_id` waits on the person.
pub(super) fn needs_body(
    page: &AgentPage,
    agent_id: &str,
    needs: Vec<Need>,
    cx: &mut Context<AgentPage>,
) -> AnyElement {
    let Some(agent) = agent_of(&page.sidebar, agent_id, cx) else {
        return div().into_any_element();
    };
    let colors = cx.theme().colors.clone();
    let amber = crate::theme::tailwind::AMBER_500.hsla();
    let subtitle: SharedString = match needs.first() {
        Some(Need::Task { title, .. }) if !title.is_empty() => title.clone().into(),
        Some(Need::Task { .. }) => cx.t("agents.card.needs.task"),
        _ if needs.len() > 1 => cx.t_with(
            "agents.card.needs.count",
            &Args::default().with("count", needs.len().to_string()),
        ),
        _ => cx.t("agents.card.needs.inConversation"),
    };
    let head = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(14.0))
        .pt(px(12.0))
        .pb(px(8.0))
        .child(MoodAvatarView::new(
            SharedString::from(format!("agent-card-needs-face-{}", agent.id)),
            &agent.avatar,
            Mood::of(AgentState::NeedsYou, false, false),
            32.0,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .debug_selector(|| "agent-card-needs".into())
                        .text_size(px(13.0))
                        .text_color(colors.foreground)
                        .child(cx.t_with(
                            "agents.card.needs.title",
                            &Args::default().with("agent", agent.name.clone()),
                        )),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(colors.muted_foreground)
                        .child(subtitle),
                ),
        );
    let mut rows: Vec<AnyElement> = Vec::new();
    for need in &needs {
        match need {
            Need::Question {
                request_id,
                text,
                options,
                star,
                single,
            } => {
                rows.push(
                    div()
                        .px(px(14.0))
                        .pb(px(6.0))
                        .text_size(px(12.5))
                        .text_color(colors.foreground)
                        .child(text.clone())
                        .into_any_element(),
                );
                if !*single {
                    continue;
                }
                for (index, label) in options.iter().enumerate().take(9) {
                    let (agent, request, answer) =
                        (agent.id.clone(), request_id.clone(), label.clone());
                    let rec = *star == Some(index);
                    rows.push(
                        div()
                            .id(SharedString::from(format!("agent-card-option-{index}")))
                            .debug_selector(move || format!("agent-card-option-{index}"))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .mx(px(8.0))
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .when(rec, |row| row.bg(amber.opacity(0.1)))
                            .hover(move |style| style.bg(amber.opacity(0.16)))
                            .on_click(cx.listener(move |page, _, window, cx| {
                                close(page, cx);
                                page.answer_from_card(&agent, &request, answer.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(16.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(colors.border)
                                    .text_size(px(10.5))
                                    .text_color(colors.muted_foreground)
                                    .child((index + 1).to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(colors.foreground)
                                    .child(shown_label(label)),
                            )
                            .when(rec, |row| row.child(div().text_color(amber).child("★")))
                            .into_any_element(),
                    );
                }
            }
            Need::Approval { what } => rows.push(
                div()
                    .px(px(14.0))
                    .pb(px(6.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(colors.foreground)
                            .child(cx.t("agents.card.needs.approval")),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(colors.muted_foreground)
                            .child(what.clone()),
                    )
                    .into_any_element(),
            ),
            Need::Task {
                task_id,
                session_id,
                title,
            } => {
                let (task, session) = (task_id.clone(), session_id.clone());
                rows.push(
                    div()
                        .id(SharedString::from(format!("agent-card-task-{task_id}")))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(amber.opacity(0.12)))
                        .on_click(cx.listener(move |page, _, _, cx| {
                            close(page, cx);
                            cx.emit(super::AgentPageEvent::OpenSession {
                                task_id: task.clone(),
                                session_id: session.clone(),
                            });
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .text_color(colors.foreground)
                                .child(if title.is_empty() {
                                    cx.t("agents.card.needs.task").to_string()
                                } else {
                                    title.clone()
                                }),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.5))
                                .text_color(colors.muted_foreground)
                                .child(cx.t("agents.card.needs.openTask")),
                        )
                        .into_any_element(),
                );
            }
        }
    }
    let answers_here = needs
        .iter()
        .any(|need| matches!(need, Need::Question { single: true, .. }));
    let conversation = agent.id.clone();
    let foot = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(12.0))
        .py(px(8.0))
        .mt(px(4.0))
        .border_t_1()
        .border_color(colors.border.opacity(0.7))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(11.0))
                .text_color(colors.muted_foreground)
                .when(answers_here, |hint| {
                    hint.child(cx.t("agents.card.needs.hereHint"))
                }),
        )
        .child(
            div().debug_selector(|| "agent-card-open".into()).child(
                Button::new("agent-card-open")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |page, _, _, cx| {
                        close(page, cx);
                        page.card_conversation(&conversation, cx);
                    }))
                    .child(cx.t("agents.notices.openRoom")),
            ),
        );
    div()
        .w(px(WIDTH))
        .flex()
        .flex_col()
        .rounded(cx.theme().radius.lg)
        .border_1()
        .border_color(colors.border.opacity(0.7))
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .shadow(crate::ui::card_shadow())
        .child(head)
        .children(rows)
        .child(foot)
        .into_any_element()
}
