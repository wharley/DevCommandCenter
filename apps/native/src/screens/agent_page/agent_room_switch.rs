//! Which room an agent's "Conversa" tab shows: the one it talked in last
//! ("Conversa completa" opens it). The project rooms leave with slice 3 of
//! the living team.

use dcc_core::domain::agent_conversation::home_project_id;

use super::AgentPage;
use crate::data::agents::AgentRecord;

/// The room it talked in last; none: Geral.
pub(crate) fn latest_room(agent: &AgentRecord) -> Option<String> {
    let home = home_project_id(&agent.id);
    agent
        .sessions
        .iter()
        .filter(|session| session.project_id == home)
        .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
        .and_then(|session| session.room.clone())
}

impl AgentPage {
    /// The room the "Conversa" tab shows for the agent on the page.
    pub(crate) fn agent_room(&self, cx: &gpui::App) -> Option<String> {
        if let Some(picked) = &self.agent_room {
            return picked.clone();
        }
        self.sidebar
            .read(cx)
            .agents()
            .iter()
            .find(|agent| agent.id == self.agent_id)
            .and_then(latest_room)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::agents::{AgentSession, AgentState};

    fn session(id: &str, room: Option<&str>, at: &str) -> AgentSession {
        AgentSession {
            session_id: id.into(),
            workspace_id: "w-home".into(),
            state: AgentState::Idle,
            completed_at: None,
            project_id: "dcc-agent-dev".into(),
            title: None,
            updated_at: at.into(),
            room: room.map(str::to_string),
        }
    }

    #[test]
    fn the_last_room_the_agent_talked_in() {
        let mut dev = super::super::editor_role::blank_agent();
        dev.id = "dev".into();
        dev.sessions = vec![
            session("s-geral", None, "2026-11-10T10:00:00Z"),
            session("s-checkout", Some("checkout"), "2026-11-10T12:00:00Z"),
        ];
        assert_eq!(latest_room(&dev).as_deref(), Some("checkout"));
        dev.sessions.pop();
        assert_eq!(latest_room(&dev), None);
    }
}
