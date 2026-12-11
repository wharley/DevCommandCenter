//! The Coordinator in the team's conversation (`agent_guide`).

use dcc_core::domain::agent_guide::GUIDE_PRESET;
use gpui::App;

use super::room::TeamRoom;

impl TeamRoom {
    /// Whether the agent `id` is the Coordinator.
    pub(super) fn is_coordinator(&self, id: &str, cx: &App) -> bool {
        self.sidebar
            .read(cx)
            .agents()
            .iter()
            .any(|agent| agent.id == id && agent.preset.as_deref() == Some(GUIDE_PRESET))
    }
}
