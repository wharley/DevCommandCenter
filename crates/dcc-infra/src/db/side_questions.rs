//! Side questions ("À parte", `/btw`): a read-only conversation about a
//! task's conversation, kept out of it. Each is a session of the same task;
//! this table is what tells it apart, so the task's lists, its status and
//! its history leave it out. The row goes in before its session exists (no
//! list may show it in between), so the side session is not a foreign key:
//! a trigger drops the row with it. Deleting the parent drops it too.

use super::*;
use std::collections::HashSet;

pub(super) const SIDE_QUESTION_TABLE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dcc_side_questions (
    session_id TEXT PRIMARY KEY NOT NULL,
    parent_session_id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (parent_session_id) REFERENCES dcc_sessions(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_dcc_side_questions_parent
    ON dcc_side_questions(parent_session_id, created_at);
CREATE INDEX IF NOT EXISTS idx_dcc_side_questions_workspace
    ON dcc_side_questions(workspace_id);
CREATE TRIGGER IF NOT EXISTS trg_dcc_side_questions_session_gone
    AFTER DELETE ON dcc_sessions
BEGIN
    DELETE FROM dcc_side_questions WHERE session_id = OLD.id;
END;
"#;

/// One side question of a conversation, oldest first in a list.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SideQuestion {
    pub session_id: String,
    pub parent_session_id: String,
    pub workspace_id: String,
    pub created_at: String,
}

fn repository_error(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

impl SqliteSessionRepo {
    /// Marks `session_id` as a side question of `parent_session_id`.
    pub fn record_side_question(
        &self,
        session_id: &SessionId,
        parent_session_id: &SessionId,
        workspace_id: &WorkspaceId,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        conn.execute(
            "INSERT OR IGNORE INTO dcc_side_questions (session_id, parent_session_id, workspace_id, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![session_id.0, parent_session_id.0, workspace_id.0, now],
        )
        .map_err(repository_error)?;
        Ok(())
    }

    /// Drops the mark of a side question whose session never started.
    pub fn forget_side_question(&self, session_id: &SessionId) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "DELETE FROM dcc_side_questions WHERE session_id = ?1",
            params![session_id.0],
        )
        .map_err(repository_error)?;
        Ok(())
    }

    /// The side questions of a conversation, oldest first.
    pub fn list_side_questions(&self, parent_session_id: &str) -> Result<Vec<SideQuestion>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let mut statement = conn
            .prepare(
                "SELECT session_id, parent_session_id, workspace_id, created_at FROM dcc_side_questions WHERE parent_session_id = ?1 ORDER BY created_at ASC, session_id ASC",
            )
            .map_err(repository_error)?;
        let rows = statement
            .query_map(params![parent_session_id], |row| {
                Ok(SideQuestion {
                    session_id: row.get(0)?,
                    parent_session_id: row.get(1)?,
                    workspace_id: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })
            .map_err(repository_error)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(repository_error)
    }

    /// The sessions of `workspace_id` that are side questions: what the
    /// task's lists and status leave out.
    pub fn side_question_ids(&self, workspace_id: &str) -> Result<HashSet<String>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let mut statement = conn
            .prepare("SELECT session_id FROM dcc_side_questions WHERE workspace_id = ?1")
            .map_err(repository_error)?;
        let rows = statement
            .query_map(params![workspace_id], |row| row.get::<_, String>(0))
            .map_err(repository_error)?;
        rows.collect::<rusqlite::Result<HashSet<_>>>()
            .map_err(repository_error)
    }

    /// The conversation `session_id` is a side question of, if it is one.
    pub fn side_question_parent(&self, session_id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.query_row(
            "SELECT parent_session_id FROM dcc_side_questions WHERE session_id = ?1",
            params![session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(repository_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_question_is_listed_under_its_conversation_and_task() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let workspace = WorkspaceId("w-1".into());
        {
            let conn = repo.conn.lock().unwrap();
            // Rows without their sessions, for this test only.
            conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        }
        repo.record_side_question(
            &SessionId("side-1".into()),
            &SessionId("main".into()),
            &workspace,
        )
        .unwrap();
        repo.record_side_question(
            &SessionId("side-2".into()),
            &SessionId("main".into()),
            &workspace,
        )
        .unwrap();
        // Recording twice keeps one row.
        repo.record_side_question(
            &SessionId("side-1".into()),
            &SessionId("main".into()),
            &workspace,
        )
        .unwrap();

        let listed: Vec<String> = repo
            .list_side_questions("main")
            .unwrap()
            .into_iter()
            .map(|side| side.session_id)
            .collect();
        assert_eq!(listed, ["side-1", "side-2"]);
        assert_eq!(
            repo.side_question_ids("w-1").unwrap(),
            HashSet::from(["side-1".to_string(), "side-2".to_string()])
        );
        assert_eq!(
            repo.side_question_parent("side-2").unwrap().as_deref(),
            Some("main")
        );
        assert_eq!(repo.side_question_parent("other").unwrap(), None);

        // A session that never started leaves no mark behind.
        repo.forget_side_question(&SessionId("side-2".into()))
            .unwrap();
        assert_eq!(repo.side_question_parent("side-2").unwrap(), None);
    }

    #[test]
    fn the_mark_comes_before_its_session_and_goes_with_it() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let session = |id: &str| {
            format!(
                "INSERT INTO dcc_sessions (id, project_id, workspace_id, provider_id, state, created_at, updated_at) VALUES ('{id}', 'p', 'w', 'fixture', 'active', 't0', 't0');"
            )
        };
        repo.conn
            .lock()
            .unwrap()
            .execute_batch(&session("main"))
            .unwrap();
        // Marked before its session exists, as a side question starts.
        repo.record_side_question(
            &SessionId("side".into()),
            &SessionId("main".into()),
            &WorkspaceId("w".into()),
        )
        .unwrap();
        let conn = repo.conn.lock().unwrap();
        conn.execute_batch(&session("side")).unwrap();
        conn.execute_batch("DELETE FROM dcc_sessions WHERE id = 'side';")
            .unwrap();
        drop(conn);
        assert_eq!(repo.side_question_parent("side").unwrap(), None);
        // Deleting the conversation takes its side questions along.
        repo.record_side_question(
            &SessionId("other".into()),
            &SessionId("main".into()),
            &WorkspaceId("w".into()),
        )
        .unwrap();
        let conn = repo.conn.lock().unwrap();
        conn.execute_batch("DELETE FROM dcc_sessions WHERE id = 'main';")
            .unwrap();
        drop(conn);
        assert!(repo.list_side_questions("main").unwrap().is_empty());
    }
}
