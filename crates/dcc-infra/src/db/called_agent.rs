//! An agent of another computer working in a task here: the person calls
//! their Reviewer (or any agent of their team) from the app, in a task that
//! lives on this machine. The agent comes with the call, as it is set at
//! that moment, so its conversation here runs with its role, model and
//! tools; it keeps its id, which is how the app finds its conversation
//! again. It is not of this computer's team: no list shows it. An agent
//! that lives here is this computer's: a call never writes over it.

use super::*;
use dcc_core::domain::called_agent::CalledAgent;

pub(super) const VISITING_COLUMN: (&str, &str) = ("visiting", "INTEGER NOT NULL DEFAULT 0");

fn repository_error(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

fn json_list(list: &[String]) -> Result<Option<String>> {
    (!list.is_empty())
        .then(|| to_string(list))
        .transpose()
        .map_err(repository_error)
}

impl SqliteSessionRepo {
    /// Takes the called agent as it is now. The same id may live on both
    /// computers (every Coordinator has one id): the one that lives here
    /// stays as the person set it here. One deleted here comes back as a
    /// visitor, not to the team.
    pub fn receive_called_agent(&self, called: &CalledAgent) -> Result<()> {
        let id = called.id.trim();
        if id.is_empty() {
            return Err(dcc_core::CoreError::InvalidInput(
                "the called agent has no id".into(),
            ));
        }
        let draft = called
            .agent
            .clone()
            .normalized()
            .map_err(dcc_core::CoreError::InvalidInput)?;
        let access = (!draft.tool_access.is_full() || draft.tool_access.has_modes())
            .then(|| to_string(&draft.tool_access))
            .transpose()
            .map_err(repository_error)?;
        let (paths, skills) = (json_list(&draft.paths)?, json_list(&draft.skills)?);
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "INSERT INTO dcc_agents (id, name, role, kickoff_prompt, provider_id, model, effort, avatar_color, avatar_arms, avatar_eyes, avatar_shape, avatar_accessory, preset, offer_prompt, extra_instructions, tool_access_json, paths_json, skills_json, created_at, updated_at, visiting)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, '', ?14, ?15, ?16, ?17, ?18, ?18, 1)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name, role = excluded.role, kickoff_prompt = excluded.kickoff_prompt,
                provider_id = excluded.provider_id, model = excluded.model, effort = excluded.effort,
                avatar_color = excluded.avatar_color, avatar_arms = excluded.avatar_arms,
                avatar_eyes = excluded.avatar_eyes, avatar_shape = excluded.avatar_shape,
                avatar_accessory = excluded.avatar_accessory, preset = excluded.preset,
                extra_instructions = excluded.extra_instructions,
                tool_access_json = excluded.tool_access_json,
                paths_json = excluded.paths_json, skills_json = excluded.skills_json,
                updated_at = excluded.updated_at,
                visiting = 1,
                deleted_at = NULL
             WHERE dcc_agents.visiting = 1 OR dcc_agents.deleted_at IS NOT NULL",
            params![
                id,
                draft.name,
                draft.role,
                draft.kickoff_prompt,
                draft.provider_id,
                draft.model,
                draft.effort,
                draft.avatar.color,
                draft.avatar.arms,
                draft.avatar.eyes,
                draft.avatar.shape,
                draft.avatar.accessory,
                called.preset,
                draft.extra_instructions,
                access,
                paths,
                skills,
                now,
            ],
        )
        .map_err(repository_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn called(id: &str, name: &str, instructions: &str) -> CalledAgent {
        let mut agent = ResidentAgentDraft::reviewer(&ReviewerPresetText::default());
        agent.name = name.into();
        agent.extra_instructions = instructions.into();
        CalledAgent {
            id: id.into(),
            preset: Some(REVIEWER_PRESET.into()),
            agent,
        }
    }

    #[test]
    fn a_called_agent_works_here_without_joining_the_team() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        repo.receive_called_agent(&called("mac-rev", "Revisor", "curto"))
            .unwrap();
        repo.receive_called_agent(&called("mac-rev", "Revisor", "olhe o frete"))
            .unwrap();
        let agent = repo.load_resident_agent("mac-rev").unwrap().unwrap();
        assert_eq!(agent.extra_instructions, "olhe o frete");
        assert_eq!(agent.preset.as_deref(), Some(REVIEWER_PRESET));
        // This machine still has (and makes) its own Reviewer, alone.
        let team = repo
            .list_resident_agents(&ReviewerPresetText::default())
            .unwrap();
        assert_eq!(
            team.iter()
                .filter(|agent| agent.preset.as_deref() == Some(REVIEWER_PRESET))
                .count(),
            1
        );
        assert!(team.iter().all(|agent| agent.id != "mac-rev"));
        assert!(repo.receive_called_agent(&called(" ", "x", "")).is_err());
    }

    #[test]
    fn a_call_never_writes_over_an_agent_that_lives_here() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let team = || {
            repo.list_resident_agents(&ReviewerPresetText::default())
                .unwrap()
        };
        let own = team().remove(0);
        repo.receive_called_agent(&called(&own.id, "Do Mac", "do Mac"))
            .unwrap();
        assert_eq!(team(), vec![own.clone()]);

        // Deleted here, it comes back as a visitor, and this computer makes
        // a Reviewer of its own.
        repo.delete_resident_agent(&own.id).unwrap();
        repo.receive_called_agent(&called(&own.id, "Do Mac", "do Mac"))
            .unwrap();
        let visitor = repo.load_resident_agent(&own.id).unwrap().unwrap();
        assert_eq!(visitor.name, "Do Mac");
        assert!(team().iter().all(|agent| agent.id != own.id));
        assert_eq!(team().len(), 1);
    }
}
