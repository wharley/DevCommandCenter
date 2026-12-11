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
            None => cx.t("agents.room.placeholder"),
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
            .agents()
            .iter()
            .flat_map(|agent| agent.sessions.iter())
            .any(|session| session.session_id == opened.session_id)
    }
}
