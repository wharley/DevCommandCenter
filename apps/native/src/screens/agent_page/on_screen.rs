//! Which conversation the page shows now, for the room notices
//! (`shell::room_notices`): the team's conversation shows every agent; an
//! agent's "Conversa" tab shows that agent alone.

use super::AgentPage;
use super::page_tabs::AgentTab;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomOnScreen {
    /// The one agent shown (its "Conversa"); none: the whole team.
    pub agent: Option<String>,
}

impl RoomOnScreen {
    /// Whether `agent_id`'s conversation is in sight.
    pub fn shows(&self, agent_id: &str) -> bool {
        self.agent.as_deref().is_none_or(|agent| agent == agent_id)
    }
}

impl AgentPage {
    /// The conversation on screen, if the page shows one.
    pub fn room_on_screen(&self, cx: &gpui::App) -> Option<RoomOnScreen> {
        if self.room_open && self.editor.is_none() {
            return Some(RoomOnScreen { agent: None });
        }
        (self.tab == AgentTab::Conversation && self.editor_is_for_agent(cx)).then(|| RoomOnScreen {
            agent: Some(self.agent_id.clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::RoomOnScreen;

    #[test]
    fn the_team_shows_every_agent_and_a_conversation_only_its_own() {
        assert!(RoomOnScreen { agent: None }.shows("dev"));
        let conversation = RoomOnScreen {
            agent: Some("dev".into()),
        };
        assert!(conversation.shows("dev"));
        assert!(!conversation.shows("qa"));
    }
}
