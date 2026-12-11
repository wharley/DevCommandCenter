//! The teammates the editor knows ("Time de código" makes the missing ones,
//! `editor_templates`): the others on the team, the Reviewer aside.

use dcc_core::domain::agent::{AgentAvatar, REVIEWER_PRESET};

use super::editor::AgentEditor;
use crate::data::agents::AgentRecord;

/// A teammate the editor offers: id, name and mascot.
pub(crate) type Teammate = (String, String, AgentAvatar);

/// The teammates of `agent`: the others, the Reviewer aside.
pub(crate) fn callable(agents: &[AgentRecord], agent_id: &str) -> Vec<Teammate> {
    agents
        .iter()
        .filter(|mate| mate.id != agent_id && mate.preset.as_deref() != Some(REVIEWER_PRESET))
        .map(|mate| (mate.id.clone(), mate.name.clone(), mate.avatar.clone()))
        .collect()
}

impl AgentEditor {
    pub(crate) fn with_teammates(mut self, teammates: Vec<Teammate>) -> Self {
        self.teammates = teammates;
        self
    }
}
