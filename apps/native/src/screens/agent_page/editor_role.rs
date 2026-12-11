//! The person's own agent: "Novo agente" opens the editor on a blank one;
//! its role (what it is and does, sent with each of its turns) is needed to
//! save. A built-in agent's role is DCC's.

use dcc_core::domain::agent::{AgentAvatar, MAX_AGENT_KICKOFF_CHARS, MAX_AGENT_ROLE_CHARS};

use super::editor::AgentEditor;
use crate::data::agents::AgentRecord;

/// The agent "Novo agente" starts from: no name or role yet, the octopus.
pub(crate) fn blank_agent() -> AgentRecord {
    AgentRecord {
        id: String::new(),
        name: String::new(),
        preset: None,
        avatar: AgentAvatar {
            color: "blue".to_string(),
            arms: 4,
            eyes: "round".to_string(),
            shape: "octopus".to_string(),
            accessory: "none".to_string(),
        },
        provider_id: None,
        model: None,
        effort: None,
        kickoff_prompt: String::new(),
        role: String::new(),
        offer_prompt: String::new(),
        extra_instructions: String::new(),
        projects: Vec::new(),
        monthly_token_limit: None,
        tool_access: Default::default(),
        auto_start_tasks: false,
        may_call: Vec::new(),
        account_id: None,
        paths: Vec::new(),
        skills: Vec::new(),
        sessions: Vec::new(),
    }
}

impl AgentEditor {
    /// "Novo agente", not saved yet.
    pub(crate) fn is_new(&self) -> bool {
        self.agent.id.is_empty()
    }

    /// A name, and for the person's own agent a role, within their limits.
    pub(crate) fn can_save(&self, cx: &gpui::App) -> bool {
        if self.name.read(cx).text().trim().is_empty() {
            return false;
        }
        if self.agent.preset.is_some() {
            return true;
        }
        let role = self.role.read(cx).text().trim().chars().count();
        let kickoff = self.kickoff.read(cx).text().trim().chars().count();
        (1..=MAX_AGENT_ROLE_CHARS).contains(&role) && kickoff <= MAX_AGENT_KICKOFF_CHARS
    }
}
