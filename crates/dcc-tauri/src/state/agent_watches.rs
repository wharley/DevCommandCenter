//! A resident agent's watches (`dcc_core::domain::agent_watch`): the ones it
//! asks for with `dcc_watch` in its own conversation, the checks the app's
//! clock saves, and "Remover" on the agent's page.

use dcc_core::domain::agent::ResidentAgent;
use dcc_core::domain::agent_watch::{AgentWatch, WatchState, WatchTarget};
use dcc_infra::db::WatchSaved;

use super::*;

impl SessionCommandState {
    pub fn list_agent_watches(&self) -> Result<Vec<AgentWatch>> {
        self.session_repo.list_agent_watches()
    }

    pub fn save_agent_watch_state(&self, id: &str, state: &WatchState) -> Result<bool> {
        self.session_repo.save_agent_watch_state(id, state)
    }

    pub fn delete_agent_watch(&self, agent_id: &str, id: &str) -> Result<bool> {
        self.session_repo.delete_agent_watch(agent_id, id)
    }

    /// The agent `session_id` is the own conversation of; watches are asked
    /// for there, and wake it there.
    pub fn watching_agent(&self, session_id: &SessionId) -> Result<ResidentAgent> {
        let agent = self.session_repo.load_session_agent(session_id)?.ok_or_else(|| {
            dcc_core::CoreError::InvalidInput("this session runs as no DCC agent".into())
        })?;
        if !self.session_repo.is_agent_home_session(session_id, &agent.id)? {
            return Err(dcc_core::CoreError::InvalidInput(
                "watches are kept in your own conversation, not in a task; ask for it there".into(),
            ));
        }
        Ok(agent)
    }

    /// A watch the agent of `session_id` asks for; the same target again is
    /// the watch it already has.
    pub fn add_watch_for_session(
        &self,
        session_id: &SessionId,
        target: WatchTarget,
        note: &str,
        every_minutes: u32,
    ) -> Result<(ResidentAgent, WatchSaved)> {
        let agent = self.watching_agent(session_id)?;
        let saved = self.session_repo.add_agent_watch(
            &agent.id,
            &session_id.0,
            target,
            note,
            every_minutes,
        )?;
        Ok((agent, saved))
    }
}
