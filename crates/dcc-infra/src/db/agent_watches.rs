//! A resident agent's watches (`dcc_core::domain::agent_watch`): what it
//! asked DCC to keep an eye on in its conversation. The target and where
//! the watch stands are kept as JSON; the app reads the table each minute.

use super::*;
use dcc_core::domain::agent_watch::{same_target, AgentWatch, WatchState, WatchTarget, MAX_WATCHES_PER_AGENT};

pub(super) const AGENT_WATCH_TABLE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dcc_agent_watches (
    id TEXT PRIMARY KEY NOT NULL,
    agent_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    target_json TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    every_minutes INTEGER NOT NULL,
    state_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    FOREIGN KEY (agent_id) REFERENCES dcc_agents(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_dcc_agent_watches_agent ON dcc_agent_watches(agent_id);
"#;

fn repository(error: impl std::fmt::Display) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

fn watch_from_row(row: &Row<'_>) -> rusqlite::Result<(AgentWatch, String, String)> {
    Ok((
        AgentWatch {
            id: row.get(0)?,
            agent_id: row.get(1)?,
            session_id: row.get(2)?,
            target: WatchTarget::CheckBack { at: String::new() },
            note: row.get(4)?,
            every_minutes: row.get(5)?,
            created_at: row.get(7)?,
            state: WatchState::default(),
        },
        row.get(3)?,
        row.get(6)?,
    ))
}

/// What happened to a watch the agent asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchSaved {
    New(AgentWatch),
    /// The same request again: the watch already there.
    Existing(AgentWatch),
}

impl SqliteSessionRepo {
    /// Every live agent's watches, oldest first.
    pub fn list_agent_watches(&self) -> Result<Vec<AgentWatch>> {
        let conn = self.conn.lock().map_err(repository)?;
        let mut statement = conn
            .prepare(
                "SELECT w.id, w.agent_id, w.session_id, w.target_json, w.note, w.every_minutes, w.state_json, w.created_at
                 FROM dcc_agent_watches w JOIN dcc_agents a ON a.id = w.agent_id
                 WHERE a.deleted_at IS NULL ORDER BY w.created_at, w.id",
            )
            .map_err(repository)?;
        let rows = statement
            .query_map([], watch_from_row)
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(repository)?;
        Ok(rows
            .into_iter()
            .filter_map(|(mut watch, target, state)| {
                watch.target = serde_json::from_str(&target).ok()?;
                watch.state = serde_json::from_str(&state).unwrap_or_default();
                Some(watch)
            })
            .collect())
    }

    /// A watch the agent asked for. The same target from the same agent is
    /// the watch already there; at most `MAX_WATCHES_PER_AGENT` per agent.
    pub fn add_agent_watch(
        &self,
        agent_id: &str,
        session_id: &str,
        target: WatchTarget,
        note: &str,
        every_minutes: u32,
    ) -> Result<WatchSaved> {
        let mine: Vec<AgentWatch> = self
            .list_agent_watches()?
            .into_iter()
            .filter(|watch| watch.agent_id == agent_id)
            .collect();
        if let Some(existing) = mine.iter().find(|watch| same_target(&watch.target, &target)) {
            return Ok(WatchSaved::Existing(existing.clone()));
        }
        if mine.len() >= MAX_WATCHES_PER_AGENT {
            return Err(dcc_core::CoreError::InvalidInput(format!(
                "an agent keeps at most {MAX_WATCHES_PER_AGENT} watches; remove one first"
            )));
        }
        let watch = AgentWatch {
            id: uuid::Uuid::new_v4().to_string(),
            agent_id: agent_id.to_string(),
            session_id: session_id.to_string(),
            target,
            note: note.trim().to_string(),
            every_minutes,
            created_at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            state: WatchState::default(),
        };
        let conn = self.conn.lock().map_err(repository)?;
        conn.execute(
            "INSERT INTO dcc_agent_watches (id, agent_id, session_id, target_json, note, every_minutes, state_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, '{}', ?7)",
            params![
                watch.id,
                watch.agent_id,
                watch.session_id,
                serde_json::to_string(&watch.target).map_err(repository)?,
                watch.note,
                watch.every_minutes,
                watch.created_at
            ],
        )
        .map_err(repository)?;
        Ok(WatchSaved::New(watch))
    }

    /// Where a watch stands after a check.
    pub fn save_agent_watch_state(&self, id: &str, state: &WatchState) -> Result<bool> {
        let conn = self.conn.lock().map_err(repository)?;
        let changed = conn
            .execute(
                "UPDATE dcc_agent_watches SET state_json = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(state).map_err(repository)?],
            )
            .map_err(repository)?;
        Ok(changed > 0)
    }

    pub fn delete_agent_watch(&self, agent_id: &str, id: &str) -> Result<bool> {
        let conn = self.conn.lock().map_err(repository)?;
        let changed = conn
            .execute(
                "DELETE FROM dcc_agent_watches WHERE id = ?1 AND agent_id = ?2",
                params![id, agent_id],
            )
            .map_err(repository)?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::agent::{ResidentAgentDraft, ReviewerPresetText};

    #[test]
    fn a_repeat_reuses_the_watch_and_removal_is_per_agent() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let mut draft = ResidentAgentDraft::reviewer(&ReviewerPresetText::default());
        draft.name = "Backend".into();
        draft.role = "APIs.".into();
        let agent = repo.save_resident_agent(None, draft).unwrap().id;
        let pr = WatchTarget::PrChecks { repository: "acme/app".into(), number: 12 };
        let WatchSaved::New(first) = repo.add_agent_watch(&agent, "s1", pr.clone(), "avisar", 5).unwrap() else {
            panic!("first is new");
        };
        let again = repo.add_agent_watch(&agent, "s1", pr, "", 5).unwrap();
        assert_eq!(again, WatchSaved::Existing(first.clone()));
        let mut state = WatchState::default();
        state.wakes_on_day = 2;
        assert!(repo.save_agent_watch_state(&first.id, &state).unwrap());
        assert_eq!(repo.list_agent_watches().unwrap()[0].state.wakes_on_day, 2);
        assert!(!repo.delete_agent_watch("other", &first.id).unwrap());
        assert!(repo.delete_agent_watch(&agent, &first.id).unwrap());
        assert!(repo.list_agent_watches().unwrap().is_empty());
    }
}
