//! The Coordinator as the team's conversation shows it: its face and name
//! in the head, where "Sala da equipe" was (`agent_guide`).

use dcc_core::domain::agent::AgentAvatar;
use dcc_core::domain::agent_guide::GUIDE_PRESET;
use gpui::{App, SharedString};

use super::room::TeamRoom;
use crate::agent::Mood;
use crate::data::agents::AgentState;
use crate::i18n::Translate;

impl TeamRoom {
    /// The Coordinator's face and its mood now, when it is on the team.
    pub(super) fn coordinator(&self, cx: &App) -> Option<(AgentAvatar, Mood)> {
        let sidebar = self.sidebar.read(cx);
        let agent = sidebar
            .agents()
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))?;
        let mood = sidebar
            .mood(&agent.id, cx)
            .unwrap_or_else(|| Mood::of(AgentState::Idle, false, false));
        Some((agent.avatar.clone(), mood))
    }

    /// Whether the agent `id` is the Coordinator.
    pub(super) fn is_coordinator(&self, id: &str, cx: &App) -> bool {
        self.sidebar
            .read(cx)
            .agents()
            .iter()
            .any(|agent| agent.id == id && agent.preset.as_deref() == Some(GUIDE_PRESET))
    }

    /// The Coordinator's name as the person keeps it.
    pub(super) fn coordinator_name(&self, cx: &App) -> SharedString {
        self.sidebar
            .read(cx)
            .agents()
            .iter()
            .find(|agent| agent.preset.as_deref() == Some(GUIDE_PRESET))
            .map(|agent| SharedString::from(agent.name.clone()))
            .unwrap_or_else(|| cx.t("agents.room.title"))
    }
}
