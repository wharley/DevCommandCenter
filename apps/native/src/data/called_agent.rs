//! An agent of this Mac's team called into a task that lives on a machine:
//! it goes along as it is set now, so its conversation there runs with the
//! same role, model and tools (`/api/v1/called-agents`). On this Mac, or for
//! an agent that lives on that machine, there is nothing to send.

use dcc_core::domain::agent::ResidentAgentDraft;
use dcc_core::domain::called_agent::CalledAgent;
use serde_json::json;

use super::agent_place;
use super::agents::AgentRecord;
use super::desktop_api::{ApiError, DesktopApi};

/// The agent as the machine takes it. Its projects, teammates and provider
/// account are this Mac's and mean nothing there: it runs on the machine's
/// own sign-in.
fn called(agent: &AgentRecord) -> CalledAgent {
    CalledAgent {
        id: agent.id.clone(),
        preset: agent.preset.clone(),
        agent: ResidentAgentDraft {
            name: agent.name.clone(),
            role: agent.role.clone(),
            kickoff_prompt: agent.kickoff_prompt.clone(),
            offer_prompt: String::new(),
            extra_instructions: agent.extra_instructions.clone(),
            provider_id: agent.provider_id.clone(),
            model: agent.model.clone(),
            effort: agent.effort.clone(),
            avatar: agent.avatar.clone(),
            projects: Vec::new(),
            monthly_token_limit: None,
            tool_access: agent.tool_access.clone(),
            auto_start_tasks: false,
            may_call: Vec::new(),
            account_id: None,
            paths: agent.paths.clone(),
            skills: agent.skills.clone(),
        },
    }
}

impl DesktopApi {
    /// The agent as it is set now, where the task runs.
    pub fn send_called_agent(&self, agent: &AgentRecord) -> Result<(), ApiError> {
        if self.machine().is_none() || agent_place::machine_of(&agent.id).is_some() {
            return Ok(());
        }
        self.post("/api/v1/called-agents", &json!(called(agent)))
            .map(|_| ())
    }

    /// Makes `session`, just started in a task, the agent's conversation.
    pub fn bind_called_agent(&self, session: &str, agent: &AgentRecord) -> Result<(), ApiError> {
        self.send_called_agent(agent)?;
        self.bind_session_agent(session, &agent.id)
    }
}
