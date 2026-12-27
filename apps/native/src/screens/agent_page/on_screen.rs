//! Which conversation the page shows now, for the room notices
//! (`shell::room_notices`): the team's conversation shows every agent; an
//! agent's conversation shows that agent alone.

use super::AgentPage;
use crate::data::agent_place::machine_of;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomOnScreen {
    /// The one agent shown (its "Conversa"); none: the whole team.
    pub agent: Option<String>,
    /// The machine whose team shows; none: this computer.
    pub place: Option<String>,
}

impl RoomOnScreen {
    /// Whether `agent_id`'s conversation is in sight.
    pub fn shows(&self, agent_id: &str) -> bool {
        match self.agent.as_deref() {
            Some(agent) => agent == agent_id,
            None => machine_of(agent_id) == self.place.as_deref(),
        }
    }
}

impl AgentPage {
    /// The conversation on screen, if the page shows one.
    pub fn room_on_screen(&self, cx: &gpui::App) -> Option<RoomOnScreen> {
        if !self.editor_is_for_agent(cx) {
            return None;
        }
        Some(RoomOnScreen {
            agent: (!self.room_open).then(|| self.agent_id.clone()),
            place: self.place.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::RoomOnScreen;

    #[test]
    fn the_team_shows_every_agent_and_a_conversation_only_its_own() {
        let team = |place: Option<&str>| RoomOnScreen {
            agent: None,
            place: place.map(str::to_string),
        };
        assert!(team(None).shows("dev"));
        // One computer's team never stands for another's.
        assert!(!team(None).shows("dev@vps"));
        assert!(team(Some("vps")).shows("dev@vps"));
        assert!(!team(Some("vps")).shows("dev"));
        let conversation = RoomOnScreen {
            agent: Some("dev".into()),
            place: None,
        };
        assert!(conversation.shows("dev"));
        assert!(!conversation.shows("qa"));
    }
}
