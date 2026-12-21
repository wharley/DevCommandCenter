//! How far each conversation is in ai-memory. Every ended turn goes there on
//! its own, so another task finds it while this one is still open; the mark
//! is the last event sent, and what comes after it is what is missing.

use super::*;
use dcc_core::domain::agent_conversation::HOME_PROJECT_PREFIX;

pub(super) const MEMORY_MARK_TABLE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dcc_ai_memory_marks (
    session_id TEXT PRIMARY KEY NOT NULL,
    sequence INTEGER NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (session_id) REFERENCES dcc_sessions(id) ON DELETE CASCADE
);
"#;

fn repository_error(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

impl SqliteSessionRepo {
    /// Queues up to `limit` conversations with an ended turn that is not in
    /// ai-memory, the latest first. One already queued keeps its retries. A
    /// resident agent's own conversation stays out: it has its own memory.
    pub fn queue_unsaved_conversations(&self, limit: usize) -> Result<usize> {
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "INSERT OR IGNORE INTO dcc_ai_memory_outbox
                 (session_id, attempts, next_attempt_at, last_error, created_at, updated_at)
             SELECT s.id, 0, ?1, NULL, ?1, ?1
               FROM (SELECT session_id, MAX(sequence) AS ended, MAX(occurred_at) AS at
                       FROM dcc_session_events
                      WHERE terminal_turn_id IS NOT NULL
                      GROUP BY session_id) turns
               JOIN dcc_sessions s ON s.id = turns.session_id
               LEFT JOIN dcc_ai_memory_marks m ON m.session_id = s.id
              WHERE turns.ended > COALESCE(m.sequence, 0)
                AND substr(s.project_id, 1, length(?2)) <> ?2
                AND NOT EXISTS (SELECT 1 FROM dcc_ai_memory_outbox o WHERE o.session_id = s.id)
              ORDER BY turns.at DESC
              LIMIT ?3",
            params![
                now,
                HOME_PROJECT_PREFIX,
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
        )
        .map_err(repository_error)
    }

    /// The last event of the session that is in ai-memory; 0 for none.
    pub fn memory_mark(&self, session_id: &SessionId) -> Result<u64> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.query_row(
            "SELECT sequence FROM dcc_ai_memory_marks WHERE session_id = ?1",
            params![session_id.0],
            |row| row.get(0),
        )
        .optional()
        .map(Option::unwrap_or_default)
        .map_err(repository_error)
    }

    pub fn set_memory_mark(&self, session_id: &SessionId, sequence: u64) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "INSERT INTO dcc_ai_memory_marks (session_id, sequence, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(session_id) DO UPDATE SET
                 sequence = MAX(sequence, excluded.sequence), updated_at = excluded.updated_at",
            params![
                session_id.0,
                sequence,
                Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
            ],
        )
        .map_err(repository_error)?;
        Ok(())
    }

    /// The projects with conversations here.
    pub fn projects_with_conversations(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let mut statement = conn
            .prepare("SELECT DISTINCT project_id FROM dcc_sessions")
            .map_err(repository_error)?;
        let rows = statement
            .query_map([], |row| row.get(0))
            .map_err(repository_error)?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(repository_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> SqliteSessionRepo {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let conn = repo.conn.lock().unwrap();
        for (session, project) in [("old", "p"), ("new", "p"), ("agent", "dcc-agent-a")] {
            conn.execute(
                "INSERT INTO dcc_sessions (id, project_id, workspace_id, provider_id, state, created_at, updated_at)
                 VALUES (?1, ?2, 'w', 'codex', 'active', '', '')",
                params![session, project],
            )
            .unwrap();
        }
        drop(conn);
        repo
    }

    fn event(repo: &SqliteSessionRepo, session: &str, sequence: i64, at: &str, ended: bool) {
        let turn = ended.then(|| format!("t{sequence}"));
        repo.conn
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO dcc_session_events
                     (event_id, session_id, sequence, occurred_at, kind_json, terminal_turn_id, terminal_kind)
                 VALUES (?1, ?2, ?3, ?4, '{}', ?5, ?6)",
                params![
                    format!("{session}-{sequence}"),
                    session,
                    sequence,
                    at,
                    turn,
                    ended.then_some("completed")
                ],
            )
            .unwrap();
    }

    fn queued(repo: &SqliteSessionRepo) -> Vec<String> {
        let mut ids: Vec<String> = repo
            .list_ai_memory_exports(10)
            .unwrap()
            .into_iter()
            .map(|entry| entry.session_id.0)
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn an_ended_turn_is_queued_until_it_is_marked() {
        let repo = repo();
        let new = SessionId("new".into());
        event(&repo, "new", 1, "2026-12-21T10:00:00Z", false);
        assert_eq!(repo.queue_unsaved_conversations(8).unwrap(), 0);
        event(&repo, "new", 2, "2026-12-21T10:01:00Z", true);
        assert_eq!(repo.queue_unsaved_conversations(8).unwrap(), 1);
        assert_eq!(repo.queue_unsaved_conversations(8).unwrap(), 0);

        repo.complete_ai_memory_export(&new).unwrap();
        repo.set_memory_mark(&new, 2).unwrap();
        assert_eq!(repo.queue_unsaved_conversations(8).unwrap(), 0);
        event(&repo, "new", 3, "2026-12-21T10:02:00Z", true);
        assert_eq!(repo.queue_unsaved_conversations(8).unwrap(), 1);
        repo.set_memory_mark(&new, 1).unwrap();
        assert_eq!(repo.memory_mark(&new).unwrap(), 2);
    }

    #[test]
    fn the_latest_goes_first_and_an_agent_never() {
        let repo = repo();
        event(&repo, "old", 1, "2026-07-01T10:00:00Z", true);
        event(&repo, "new", 1, "2026-12-21T10:00:00Z", true);
        event(&repo, "agent", 1, "2026-12-21T11:00:00Z", true);
        assert_eq!(repo.queue_unsaved_conversations(1).unwrap(), 1);
        assert_eq!(queued(&repo), ["new"]);
        assert_eq!(repo.queue_unsaved_conversations(8).unwrap(), 1);
        assert_eq!(queued(&repo), ["new", "old"]);
    }
}
