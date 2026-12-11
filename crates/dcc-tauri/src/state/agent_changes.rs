//! Changes an agent proposes with `dcc_propose_change`
//! (`dcc_core::domain::agent_change`): the agent and the projects come by
//! the names the agent reads in `dcc_team_state` and are kept by id, with what each was when proposed; "Aplicar" writes it and
//! "Descartar" answers it.

use dcc_core::domain::agent::{ResidentAgent, ReviewerPresetText};
use dcc_core::domain::agent_change::{clean_reason, AgentChange, Change};

use super::*;

/// What the agent writes in the tool's call.
#[derive(Clone, Debug, Default)]
pub struct ProposedChange {
    /// The agent the change is about, by name.
    pub agent: String,
    /// The agent's new projects by name; "all" or none: every project.
    pub projects: Vec<String>,
    pub reason: String,
}

fn invalid(message: String) -> dcc_core::CoreError {
    dcc_core::CoreError::InvalidInput(message)
}

impl SessionCommandState {
    pub(super) fn agent_of_name(&self, name: &str) -> Result<ResidentAgent> {
        let agents = self
            .session_repo
            .list_stored_resident_agents(&ReviewerPresetText::default())?;
        let wanted = name.trim().trim_start_matches('@');
        agents
            .iter()
            .find(|agent| agent.name.trim().eq_ignore_ascii_case(wanted))
            .cloned()
            .ok_or_else(|| {
                invalid(format!(
                    "no agent named \"{wanted}\"; the team is: {}",
                    agents
                        .iter()
                        .map(|agent| agent.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })
    }

    pub(super) fn project_of_name(&self, name: &str) -> Result<String> {
        crate::agent_task::find_project(&self.db_path, name, false, None)
            .map(|target| target.project_id)
            .map_err(invalid)
    }

    /// The change as it is kept: ids, with what each field is now.
    fn resolve_change(&self, proposed: &ProposedChange) -> Result<Change> {
        let agent = self.agent_of_name(&proposed.agent)?;
        let names = &proposed.projects;
        let all = names.is_empty()
            || names
                .iter()
                .all(|name| ["all", "todos"].contains(&name.trim().to_lowercase().as_str()));
        let mut after = Vec::new();
        if !all {
            for name in names {
                let id = self.project_of_name(name)?;
                if !after.contains(&id) {
                    after.push(id);
                }
            }
        }
        Ok(Change::Projects {
            agent_id: agent.id,
            before: agent.projects,
            after,
        })
    }

    /// The change the agent of `session_id` proposes; its name comes back.
    pub fn propose_change_for_session(
        &self,
        session_id: &SessionId,
        proposed: ProposedChange,
    ) -> Result<(String, AgentChange)> {
        let agent = self
            .session_repo
            .load_session_agent(session_id)?
            .ok_or_else(|| invalid("this session runs as no DCC agent".into()))?;
        let change = self.resolve_change(&proposed)?;
        if !change.changes_something() {
            return Err(invalid(
                "it is already set like that; nothing to change".into(),
            ));
        }
        let kept = self.session_repo.add_agent_change(
            &agent.id,
            &session_id.0,
            &change,
            &clean_reason(&proposed.reason),
        )?;
        Ok((agent.name, kept))
    }

    pub fn waiting_agent_changes(&self) -> Result<Vec<AgentChange>> {
        self.session_repo.waiting_agent_changes()
    }

    /// "Aplicar": written and answered; none if it was already answered. An
    /// agent that is gone answers it and says so.
    pub fn accept_agent_change(&self, id: &str) -> Result<Option<AgentChange>> {
        let Some(waiting) = self
            .session_repo
            .waiting_agent_changes()?
            .into_iter()
            .find(|change| change.id == id)
        else {
            return Ok(None);
        };
        // What goes without asking is written by the app, where the person
        // clicked; the server turns none of it on.
        if waiting.change.is_grant() {
            return Err(invalid(
                "this is applied in the app, by the person's own click".into(),
            ));
        }
        let written = self.session_repo.apply_agent_change(&waiting.change)?;
        self.session_repo.answer_agent_change(id)?;
        if !written {
            return Err(invalid(
                "what this change was about no longer exists".into(),
            ));
        }
        Ok(Some(waiting))
    }

    /// "Descartar".
    pub fn dismiss_agent_change(&self, id: &str) -> Result<bool> {
        Ok(self.session_repo.answer_agent_change(id)?.is_some())
    }
}
