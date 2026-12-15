//! The person's own agent: "Novo agente" opens the editor on a blank one; a
//! name and its projects are needed to create it, "O que faz" is optional
//! (Synara #2661). A built-in agent's role is DCC's.

/// What "Criar" says is missing, by its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Missing {
    Name,
    Projects,
}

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

    /// What "Criar" still needs, in the order the sheet asks it: a name
    /// (the code team brings its own) and, for a new agent, its projects.
    pub(crate) fn missing(&self, cx: &gpui::App) -> Vec<Missing> {
        let mut missing = Vec::new();
        if !self.team && self.name.read(cx).text().trim().is_empty() {
            missing.push(Missing::Name);
        }
        if self.is_new() && !self.projects_chosen {
            missing.push(Missing::Projects);
        }
        missing
    }

    /// Nothing missing, and "O que faz" (optional) within its limit.
    pub(crate) fn can_save(&self, cx: &gpui::App) -> bool {
        if !self.missing(cx).is_empty() {
            return false;
        }
        if self.agent.preset.is_some() {
            return true;
        }
        let role = self.role.read(cx).text().trim().chars().count();
        let kickoff = self.kickoff.read(cx).text().trim().chars().count();
        role <= MAX_AGENT_ROLE_CHARS && kickoff <= MAX_AGENT_KICKOFF_CHARS
    }
}
