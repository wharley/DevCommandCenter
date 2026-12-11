//! "Esperando Frontend e QA" on top of the composer of whoever asked
//! (Compozy): the colleagues running a task opened from this conversation,
//! with their faces, and "Parar" that stops those tasks' turns. Gone once
//! they finish; the result card says the rest.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::room::TeamRoom;
use crate::agent::AgentAvatarView;
use crate::data::agents::AgentRecord;
use crate::i18n::{Args, Translate};
use crate::theme::ActiveTheme;
use crate::ui::{Button, ButtonSize, ButtonVariant};

/// "Frontend", "Frontend e QA", "Frontend, QA e Docs".
pub(crate) fn names_list(names: &[String], and: &str) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} {and} {last}", rest.join(", ")),
    }
}

impl TeamRoom {
    /// The agents this conversation waits for, and their tasks' turns.
    fn waiting_for(
        &self,
        agents: &[AgentRecord],
        cx: &gpui::App,
    ) -> (Vec<AgentRecord>, Vec<String>) {
        let mut waited: Vec<AgentRecord> = Vec::new();
        let mut sessions = Vec::new();
        for task in self.running_here(cx) {
            sessions.extend(task.task_session_id.clone());
            let Some(agent) = agents.iter().find(|agent| agent.id == task.agent_id) else {
                continue;
            };
            if !waited.iter().any(|seen| seen.id == agent.id) {
                waited.push(agent.clone());
            }
        }
        (waited, sessions)
    }

    pub(super) fn waiting_strip(
        &self,
        agents: &[AgentRecord],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (waited, sessions) = self.waiting_for(agents, cx);
        if waited.is_empty() {
            return None;
        }
        let colors = cx.theme().colors.clone();
        let names: Vec<String> = waited.iter().map(|agent| agent.name.clone()).collect();
        let text: SharedString = cx.t_with(
            "agents.room.waiting",
            &Args::default().with("names", names_list(&names, &cx.t("agents.room.and"))),
        );
        let stopping = !sessions.is_empty()
            && sessions
                .iter()
                .all(|session| self.live.stopping.contains(session));
        let stop = Button::new("room-waiting-stop")
            .variant(ButtonVariant::Ghost)
            .size(ButtonSize::Sm)
            .height(24.0)
            .padding_x(8.0)
            .text_size(11.5)
            .muted()
            .disabled(sessions.is_empty() || stopping)
            .on_click(cx.listener(move |room, _, _, cx| {
                for session in sessions.clone() {
                    room.stop_turn(session, cx);
                }
            }))
            .child(cx.t(if stopping {
                "agents.room.live.stopping"
            } else {
                "agents.room.live.stop"
            }));
        Some(
            div()
                .debug_selector(|| "room-waiting".into())
                .flex()
                .items_center()
                .gap(px(8.0))
                .pl(px(12.0))
                .pr(px(6.0))
                .py(px(4.0))
                .border_b_1()
                .border_color(colors.border)
                .text_size(px(11.5))
                .text_color(colors.muted_foreground)
                .children(waited.iter().enumerate().map(|(index, agent)| {
                    AgentAvatarView::new(("room-waiting-face", index), &agent.avatar, None, 16.0)
                }))
                .child(div().flex_1().min_w_0().truncate().child(text))
                .child(stop)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::names_list;

    #[test]
    fn the_names_read_as_a_sentence() {
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(names_list(&names(&[]), "e"), "");
        assert_eq!(names_list(&names(&["Frontend"]), "e"), "Frontend");
        assert_eq!(
            names_list(&names(&["Frontend", "QA"]), "e"),
            "Frontend e QA"
        );
        assert_eq!(
            names_list(&names(&["Frontend", "QA", "Docs"]), "and"),
            "Frontend, QA and Docs"
        );
    }
}
