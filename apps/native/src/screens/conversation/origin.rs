//! The line under the task's header (Compozy): who asked for the task and
//! where it started — "Pedido pelo Coordenador, da sua conversa às 14:02 ·
//! Abrir conversa" — and, at its end, who works in it ("trabalhando:" with
//! the agent's face). A task asked in a Slack thread someone pasted says so,
//! with the thread one click away. The origin is read once from the
//! database as the task opens (`data::task_origin`); the agent at work
//! comes from the shell. A task the person made, from no thread and with
//! no agent in it, shows nothing.

use std::time::Duration;

use dcc_core::domain::agent::AgentAvatar;
use gpui::{AnyElement, Context, FontWeight, SharedString, Task, div, prelude::*, px};

use super::{ConversationEvent, ConversationView};
use crate::agent::AgentAvatarView;
use crate::data::agent_place::machine_of;
use crate::data::task_origin::{OriginRead, asked};
use crate::data::task_place::TaskPlace;
use crate::data::time::at_words;
use crate::i18n::{Args, I18n, Locale, Translate};
use crate::theme::ActiveTheme;
use crate::ui::Icon;

/// The wait before a computer that did not answer is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(10);
/// The face on the line.
const FACE: f32 = 16.0;

#[derive(Default)]
pub(crate) struct TaskOriginState {
    pub(crate) read: Option<OriginRead>,
    /// The machine the task was known to be on when it was asked.
    pub(crate) machine: Option<String>,
    _reading: Option<Task<()>>,
}

/// The agent the task belongs to, for "trabalhando:".
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WorkingAgent {
    pub name: String,
    pub avatar: AgentAvatar,
}

impl ConversationView {
    /// Another task: its origin is read (a test sets its own).
    pub(super) fn read_origin(&mut self, task_id: &str, cx: &mut Context<Self>) {
        self.origin = TaskOriginState {
            machine: TaskPlace::machine_of_task(task_id),
            ..TaskOriginState::default()
        };
        if cfg!(test) {
            return;
        }
        let task = task_id.to_string();
        self.origin._reading = Some(cx.spawn(async move |view, cx| {
            // Until its computer answers; another task opened ends this.
            let read = loop {
                let wanted = task.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move { crate::data::task_origin::read_task(&wanted) })
                    .await;
                if let Ok(read) = read {
                    break read;
                }
                cx.background_executor().timer(ASK_AGAIN).await;
            };
            let _ = view.update(cx, |view, cx| {
                if view.task_id.as_deref() == Some(task.as_str()) && read.is_some() {
                    view.origin.read = read;
                    cx.notify();
                }
            });
        }));
    }

    /// A task opened with the app is asked before the list says which
    /// machine has it: asked again there once it does.
    pub(super) fn follow_origin(
        &mut self,
        task_id: &str,
        machine: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.origin.machine.as_deref() != machine {
            self.read_origin(task_id, cx);
        }
    }

    /// Set by the shell as the task or the team changes.
    pub(crate) fn set_working_agent(
        &mut self,
        agent: Option<WorkingAgent>,
        cx: &mut Context<Self>,
    ) {
        if self.working_agent != agent {
            self.working_agent = agent;
            cx.notify();
        }
    }

    /// "Pedido pelo X, …" with X's face and the link to its conversation;
    /// from a Slack thread someone pasted, "Pedido num fio do Slack ·
    /// passado pelo X · Abrir fio · Abrir conversa".
    fn asked_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let read = self.origin.read.as_ref()?;
        let line = asked(&read.origin);
        let thread = read.thread.clone();
        if line.is_none() && thread.is_none() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let english = cx.global::<I18n>().locale() == Locale::En;
        let asker = line.as_ref().and_then(|line| {
            let team = self.team.read(cx);
            // By its name, among the agents of the computer the task is on.
            let there = |id: &str| machine_of(id) == team.machine.as_deref();
            team.agents
                .iter()
                .find(|agent| match &line.by_id {
                    Some(id) => &agent.id == id,
                    None => agent.name == line.by && there(&agent.id),
                })
                .cloned()
        });
        let face = match &asker {
            Some(agent) => AgentAvatarView::new("task-origin-asker", &agent.avatar, None, FACE)
                .into_any_element(),
            None if thread.is_some() => Icon::new("hash")
                .size(13.0)
                .color(colors.muted_foreground)
                .into_any_element(),
            None => gpui::Empty.into_any_element(),
        };
        let target = line
            .as_ref()
            .and_then(|line| line.by_id.clone())
            .or_else(|| asker.as_ref().map(|agent| agent.id.clone()));
        let strong = |text: String| {
            div()
                .flex_none()
                .text_color(colors.foreground)
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        let link = |id: &'static str, text: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_none()
                .text_color(colors.foreground)
                .underline()
                .cursor_pointer()
                .child(text)
        };
        // The words, then the links, "·" between.
        let mut pieces: Vec<AnyElement> = Vec::new();
        match (&thread, &line) {
            (Some(_), by) => {
                pieces.push(
                    div()
                        .flex_none()
                        .child(cx.t("origin.asked.slack"))
                        .into_any_element(),
                );
                if let Some(by) = by {
                    pieces.push(
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(4.0))
                            .child(cx.t("origin.asked.passedBy"))
                            .child(strong(by.by.clone()))
                            .into_any_element(),
                    );
                }
            }
            (None, Some(by)) => {
                let start: Option<SharedString> = by.start.map(|key| {
                    cx.t_with(
                        key,
                        &Args::default().with("when", at_words(&by.at, english)),
                    )
                });
                let name = match start {
                    Some(_) => format!("{},", by.by),
                    None => by.by.clone(),
                };
                pieces.push(
                    div()
                        .flex()
                        .min_w_0()
                        .gap(px(4.0))
                        .child(div().flex_none().child(cx.t("origin.asked.by")))
                        .child(strong(name))
                        .children(start.map(|start| div().truncate().child(start)))
                        .into_any_element(),
                );
            }
            (None, None) => {}
        }
        if let Some(thread) = thread {
            let url = thread.url.clone();
            pieces.push(
                link("task-origin-thread", cx.t("origin.asked.openThread"))
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
            );
        }
        if let Some(agent_id) = target {
            pieces.push(
                link("task-origin-open", cx.t("origin.asked.openConversation"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(ConversationEvent::OpenAgentRoom {
                            agent_id: agent_id.clone(),
                        })
                    }))
                    .into_any_element(),
            );
        }
        let mut row = div().flex().min_w_0().items_center().gap(px(4.0));
        for (index, piece) in pieces.into_iter().enumerate() {
            if index > 0 {
                row = row.child(div().flex_none().child("·"));
            }
            row = row.child(piece);
        }
        Some(
            div()
                .debug_selector(|| "task-origin-asked".into())
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(8.0))
                .child(face)
                .child(row)
                .into_any_element(),
        )
    }

    /// "trabalhando:" and the agent the task belongs to.
    fn working_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let agent = self.working_agent.as_ref()?;
        Some(
            div()
                .debug_selector(|| "task-origin-working".into())
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .child(cx.t("origin.working"))
                .child(AgentAvatarView::new(
                    "task-origin-worker",
                    &agent.avatar,
                    None,
                    FACE,
                ))
                .child(agent.name.clone())
                .into_any_element(),
        )
    }

    pub(super) fn origin_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let asked = self.asked_line(cx);
        let working = self.working_line(cx);
        if asked.is_none() && working.is_none() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        Some(
            div()
                .debug_selector(|| "task-origin".into())
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .border_b_1()
                .border_color(colors.border.opacity(0.6))
                .bg(colors.background.opacity(0.95))
                .px(px(16.0))
                .py(px(8.0))
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .children(asked)
                .child(div().flex_1())
                .children(working)
                .into_any_element(),
        )
    }
}
