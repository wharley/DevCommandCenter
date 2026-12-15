//! Small reads of a conversation and its task without loading their
//! history: when its last turn ended, the task's name, and the stamp that
//! tells the phone the history moved.

use super::*;

/// What left with the living team's slice 3: the project rooms
/// (`dcc_agent_rooms`, `dcc_room_leads`; one conversation per agent) and the
/// sources (`dcc_agent_sources`, with the changes proposed to them), which
/// are DCC Bot's now.
pub(super) const LEFT_WITH_SLICE_3_SQL: &str = "DROP TABLE IF EXISTS dcc_agent_rooms;
DROP TABLE IF EXISTS dcc_room_leads;
DROP TABLE IF EXISTS dcc_agent_sources;
DELETE FROM dcc_agent_changes WHERE json_extract(change_json, '$.kind') = 'source';";

/// A task's row as the project notes read it (`task_note_row`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskNoteRow {
    pub name: String,
    pub project_id: String,
    /// As stored: ready, completed, archived…
    pub state: String,
    pub updated_at: String,
    /// Empty when the task has no branch bound.
    pub branch: String,
}

fn repository_error(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

impl SqliteSessionRepo {
    /// When `session_id`'s last turn ended (completed or stopped), without
    /// reading its history.
    pub fn last_turn_end(&self, session_id: &SessionId) -> Result<Option<String>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.query_row(
            "SELECT occurred_at FROM dcc_session_events
              WHERE session_id = ?1
                AND json_extract(kind_json, '$.type') IN ('turn_completed', 'turn_aborted')
              ORDER BY sequence DESC LIMIT 1",
            params![session_id.0],
            |row| row.get(0),
        )
        .optional()
        .map_err(repository_error)
    }

    /// A task as the project notes tell it: its name, project, state, the
    /// branch its conversation is on and when it last changed.
    pub fn task_note_row(&self, workspace_id: &str) -> Option<TaskNoteRow> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT w.name, w.project_id, w.state, w.updated_at, b.branch
               FROM dcc_workspaces w
               LEFT JOIN dcc_local_branch_bindings b ON b.workspace_id = w.id
              WHERE w.id = ?1",
            params![workspace_id],
            |row| {
                Ok(TaskNoteRow {
                    name: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    project_id: row.get(1)?,
                    state: row.get(2)?,
                    updated_at: row.get(3)?,
                    branch: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                })
            },
        )
        .ok()
    }

    /// A task's name, as the sidebar shows it.
    pub fn workspace_name(&self, workspace_id: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT name FROM dcc_workspaces WHERE id = ?1",
            params![workspace_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .filter(|name| !name.trim().is_empty())
    }

    /// What tells a conversation's history changed, without reading it:
    /// how many events, the highest sequence and the newest row (a rewind
    /// that drops events and writes new ones moves the last). The phone
    /// keeps a conversation's lines until this moves.
    pub fn session_event_stamp(&self, session_id: &SessionId) -> Result<(i64, i64, i64)> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.query_row(
            "SELECT COUNT(*), COALESCE(MAX(sequence), 0), COALESCE(MAX(rowid), 0)
               FROM dcc_session_events WHERE session_id = ?1",
            params![session_id.0],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(repository_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_with_no_events_reads_empty() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let session = SessionId("s-1".into());
        assert_eq!(repo.session_event_stamp(&session).unwrap(), (0, 0, 0));
        assert_eq!(repo.last_turn_end(&session).unwrap(), None);
        assert_eq!(repo.workspace_name("nope"), None);
    }

    #[test]
    fn the_rooms_and_the_sources_leave_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("database.sqlite");
        {
            let repo = SqliteSessionRepo::open(&path).unwrap();
            let conn = repo.conn.lock().unwrap();
            conn.execute_batch(
                "CREATE TABLE dcc_agent_rooms (session_id TEXT PRIMARY KEY);
                 CREATE TABLE dcc_room_leads (room TEXT PRIMARY KEY);
                 CREATE TABLE dcc_agent_sources (id TEXT PRIMARY KEY);
                 INSERT INTO dcc_agent_changes (id, agent_id, session_id, change_json, reason, created_at)
                   VALUES ('c-src', 'a', 's', '{\"kind\":\"source\"}', '', 't'),
                          ('c-prj', 'a', 's', '{\"kind\":\"projects\"}', '', 't');",
            )
            .unwrap();
        }
        let repo = SqliteSessionRepo::open(&path).unwrap();
        let conn = repo.conn.lock().unwrap();
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('dcc_agent_rooms', 'dcc_room_leads', 'dcc_agent_sources')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0);
        let changes: Vec<String> = conn
            .prepare("SELECT id FROM dcc_agent_changes")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(changes, ["c-prj"]);
    }
}
