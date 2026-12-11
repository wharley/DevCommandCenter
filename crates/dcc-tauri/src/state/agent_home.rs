//! An agent's own conversation: the one, for every project, where the person
//! and its teammates talk to it.

use dcc_core::domain::agent_conversation::home_project_id;

use super::*;

impl SessionCommandState {
    /// The project whose notes a turn of `session_id` carries: its task's.
    pub fn memory_project_of_session(&self, session_id: &SessionId) -> Result<Option<String>> {
        self.session_repo.memory_project_of_session(&session_id.0)
    }

    /// `agent_id`'s own conversation, the most recent one.
    pub fn agent_home_session(&self, agent_id: &str) -> Result<Option<String>> {
        let home = home_project_id(agent_id);
        Ok(self
            .list_agent_session_bindings()?
            .into_iter()
            .filter(|binding| binding.agent_id == agent_id && binding.project_id == home)
            .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
            .map(|binding| binding.session_id))
    }
}
