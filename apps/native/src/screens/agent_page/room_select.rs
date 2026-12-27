//! What the team's conversation says about itself: the field's hint, and
//! which task results it leaves out because a conversation already carries
//! them.

use super::room::TeamRoom;
use crate::data::room_inbox::InboxCard;
use crate::i18n::{Args, Translate};

impl TeamRoom {
    /// The field's hint: the agent shown alone, or the team.
    pub(crate) fn placeholder_text(&self, cx: &gpui::App) -> gpui::SharedString {
        match self.focused(cx) {
            Some(agent) => cx.t_with(
                "agents.room.placeholderAgent",
                &Args::default().with("agent", agent.name),
            ),
            None if self.sidebar.read(cx).machine_teams().is_empty() => {
                cx.t("agents.room.placeholder")
            }
            // With more than one computer, whose Coordinator it is.
            None => match self.machine(cx) {
                Some(team) => cx.t_with(
                    "agents.computers.placeholder",
                    &super::team_computers::machine_args(&team.name),
                ),
                None if cfg!(target_os = "macos") => cx.t("agents.computers.placeholderHere"),
                None => cx.t("agents.computers.placeholderHereOther"),
            },
        }
    }

    /// The hint again once a machine is paired, renamed or removed.
    pub(crate) fn refresh_placeholder(&mut self, cx: &mut gpui::Context<Self>) {
        let hint = self.placeholder_text(cx);
        if hint != self.hint {
            self.hint = hint.clone();
            self.input
                .update(cx, |area, cx| area.set_placeholder(hint, cx));
        }
    }

    /// A result of a task an agent opened from its conversation: that
    /// conversation already carries its report, so no card of its own.
    pub(crate) fn asked_in(&self, card: &InboxCard, cx: &gpui::App) -> bool {
        let crate::data::room_inbox::CardKind::TaskResult { workspace_id, .. } = &card.kind else {
            return false;
        };
        let sidebar = self.sidebar.read(cx);
        let Some(opened) = sidebar.opened_tasks().get(workspace_id) else {
            return false;
        };
        sidebar
            .everyone()
            .flat_map(|agent| agent.sessions.iter())
            .any(|session| session.session_id == opened.session_id)
    }
}
