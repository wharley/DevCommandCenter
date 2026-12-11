//! What an agent's profile reads (`dcc_core::domain::agent_profile`): the
//! turns its sessions finished since a moment, the turns that asked the
//! person, and the month's spend by project. One read each, through the
//! agent's sessions (`dcc_session_agents`, indexed by agent), when the page
//! opens.

use super::*;
use dcc_core::domain::agent_budget::{AgentSpend, counted_tokens};
use dcc_core::domain::agent_conversation::home_agent_id;
use dcc_core::domain::agent_profile::{AskedTurn, ProfileTurn};

impl SqliteSessionRepo {
    /// The turns the agent's sessions finished at or after `since`, and
    /// those that asked the person (a question or an approval).
    pub fn agent_profile_turns(
        &self,
        agent_id: &str,
        since: &str,
    ) -> Result<(Vec<ProfileTurn>, Vec<AskedTurn>)> {
        let conn = self
            .conn
            .lock()
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let mut statement = conn
            .prepare(
                "SELECT e.session_id, s.project_id, e.occurred_at,
                        json_extract(e.kind_json, '$.type'),
                        json_extract(e.kind_json, '$.turnId')
                 FROM dcc_session_agents a
                 JOIN dcc_sessions s ON s.id = a.session_id
                 JOIN dcc_session_events e ON e.session_id = a.session_id
                 WHERE a.agent_id = ?1 AND e.occurred_at >= ?2
                   AND json_extract(e.kind_json, '$.type') IN
                       ('turn_completed', 'turn_permission_requested', 'turn_user_input_requested')",
            )
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let rows = statement
            .query_map(params![agent_id, since], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let mut turns = Vec::new();
        let mut asked = Vec::new();
        for (session_id, project_id, at, kind, turn_id) in rows {
            let Some(turn_id) = turn_id else { continue };
            if kind.as_deref() == Some("turn_completed") {
                turns.push(ProfileTurn {
                    session_id,
                    turn_id,
                    finished_at: at,
                    in_task: home_agent_id(&project_id).is_none(),
                });
            } else {
                asked.push((session_id, turn_id));
            }
        }
        Ok((turns, asked))
    }

    /// What the agent spent since `since`, by project, the most first.
    pub fn agent_spend_by_project(
        &self,
        agent_id: &str,
        since: &str,
    ) -> Result<Vec<(String, AgentSpend)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let mut statement = conn
            .prepare(
                "SELECT s.project_id, u.total_tokens, u.cached_input_tokens, u.cost_usd, u.turn_id
                 FROM dcc_turn_model_usage u
                 JOIN dcc_session_agents a ON a.session_id = u.session_id
                 JOIN dcc_sessions s ON s.id = u.session_id
                 WHERE a.agent_id = ?1 AND u.recorded_at >= ?2",
            )
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let rows = statement
            .query_map(params![agent_id, since], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<f64>>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let mut by_project: Vec<(String, AgentSpend, std::collections::HashSet<String>)> =
            Vec::new();
        for (project, total, cached, cost, turn) in rows {
            let index = match by_project.iter().position(|(id, ..)| *id == project) {
                Some(index) => index,
                None => {
                    by_project.push((project, AgentSpend::default(), Default::default()));
                    by_project.len() - 1
                }
            };
            let (_, spend, turns) = &mut by_project[index];
            spend.tokens += counted_tokens(total.max(0) as u64, cached.max(0) as u64);
            if let Some(cost) = cost {
                *spend.cost_usd.get_or_insert(0.0) += cost;
            }
            turns.insert(turn);
        }
        let mut spent: Vec<(String, AgentSpend)> = by_project
            .into_iter()
            .map(|(project, mut spend, turns)| {
                spend.turns = turns.len() as u64;
                (project, spend)
            })
            .collect();
        spent.sort_by(|a, b| b.1.tokens.cmp(&a.1.tokens));
        Ok(spent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::agent::{ResidentAgentDraft, ReviewerPresetText};
    use dcc_core::domain::agent_conversation::home_project_id;

    #[test]
    fn a_profile_reads_its_turns_what_asked_and_its_spend_by_project() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let mut draft = ResidentAgentDraft::reviewer(&ReviewerPresetText::default());
        draft.name = "QA".into();
        draft.role = "Teste.".into();
        let qa = repo.save_resident_agent(None, draft).unwrap();
        let home = home_project_id(&qa.id);
        {
            let conn = repo.conn.lock().unwrap();
            for (session, project) in [("s-home", home.as_str()), ("s-task", "shop")] {
                conn.execute(
                    "INSERT INTO dcc_sessions (id, project_id, workspace_id, provider_id, state, created_at, updated_at) VALUES (?1, ?2, 'w', 'codex', 'active', 't', 't')",
                    params![session, project],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO dcc_session_agents (session_id, agent_id, created_at) VALUES (?1, ?2, 't')",
                    params![session, qa.id],
                )
                .unwrap();
            }
            for (sequence, session, kind, at) in [
                (
                    1,
                    "s-home",
                    r#"{"type":"turn_completed","turnId":"h1"}"#,
                    "2026-12-10T10:00:00Z",
                ),
                (
                    1,
                    "s-task",
                    r#"{"type":"turn_permission_requested","turnId":"k1","requestId":"r"}"#,
                    "2026-12-10T11:00:00Z",
                ),
                (
                    2,
                    "s-task",
                    r#"{"type":"turn_completed","turnId":"k1"}"#,
                    "2026-12-10T11:05:00Z",
                ),
                (
                    3,
                    "s-task",
                    r#"{"type":"turn_completed","turnId":"k0"}"#,
                    "2026-11-01T11:05:00Z",
                ),
            ] {
                conn.execute(
                    "INSERT INTO dcc_session_events (event_id, session_id, sequence, occurred_at, kind_json) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![format!("{session}-{sequence}"), session, sequence, at, kind],
                )
                .unwrap();
            }
            for (session, turn, total, cost) in [
                ("s-task", "k1", 1_000, Some(0.5)),
                ("s-home", "h1", 100, None),
                ("s-task", "k0", 9_000, Some(9.0)),
            ] {
                let at = if turn == "k0" {
                    "2026-11-01T11:05:00.000Z"
                } else {
                    "2026-12-10T10:00:00.000Z"
                };
                conn.execute(
                    "INSERT INTO dcc_turn_model_usage (session_id, turn_id, model, total_tokens, cost_usd, recorded_at) VALUES (?1, ?2, 'm', ?3, ?4, ?5)",
                    params![session, turn, total, cost, at],
                )
                .unwrap();
            }
        }
        let (turns, asked) = repo
            .agent_profile_turns(&qa.id, "2026-12-01T00:00:00Z")
            .unwrap();
        let mut finished: Vec<(&str, bool)> = turns
            .iter()
            .map(|turn| (turn.turn_id.as_str(), turn.in_task))
            .collect();
        finished.sort();
        assert_eq!(finished, vec![("h1", false), ("k1", true)]);
        assert_eq!(asked, vec![("s-task".to_string(), "k1".to_string())]);

        let spent = repo
            .agent_spend_by_project(&qa.id, "2026-12-01T00:00:00.000Z")
            .unwrap();
        assert_eq!(spent.len(), 2);
        assert_eq!(spent[0].0, "shop");
        assert_eq!(spent[0].1.tokens, 1_000);
        assert_eq!(spent[0].1.cost_usd, Some(0.5));
        assert_eq!(spent[1].0, home);
        assert_eq!(spent[1].1.cost_usd, None);
    }
}
