//! What changes in the records of a conversation without a project: its
//! folder (`conversation_folder::name_after`; its task and its project know
//! it by the path, the project also as its id), the project it becomes and
//! the offer to become one.

use std::path::Path;

use super::*;

fn failed(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

/// Every table of DCC's that says which project a row is of.
fn tables_of_projects(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare(
        "SELECT m.name FROM sqlite_master m, pragma_table_info(m.name) c
         WHERE m.type = 'table' AND substr(m.name, 1, 4) = 'dcc_' AND c.name = 'project_id'",
    )?
    .query_map([], |row| row.get(0))?
    .collect()
}

impl SqliteWorkspaceRepo {
    /// Makes the hidden project `from` the person's project `to`, called
    /// `name`, in every record that names it, all or none. The folder and the
    /// task stay the same.
    pub fn make_persons_project(&self, from: &str, to: &str, name: &str) -> Result<()> {
        let mut conn = self.conn.lock().map_err(failed)?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(failed)?;
        let taken: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM dcc_repositories WHERE project_id = ?1)",
                params![to],
                |row| row.get(0),
            )
            .map_err(failed)?;
        if taken {
            return Err(failed(format!("there is a project {to} already")));
        }
        for table in tables_of_projects(&tx).map_err(failed)? {
            tx.execute(
                &format!("UPDATE {table} SET project_id = ?2 WHERE project_id = ?1"),
                params![from, to],
            )
            .map_err(failed)?;
        }
        tx.execute(
            "UPDATE dcc_repositories SET display_name = ?2, updated_at = ?3 WHERE project_id = ?1",
            params![to, name, Utc::now().to_rfc3339()],
        )
        .map_err(failed)?;
        tx.commit().map_err(failed)
    }

    /// Whether the person already answered the offer to make it a project.
    pub fn project_offer_answered(&self, id: &WorkspaceId) -> Result<bool> {
        let conn = self.conn.lock().map_err(failed)?;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM dcc_conversation_offers WHERE workspace_id = ?1)",
            params![id.0],
            |row| row.get(0),
        )
        .map_err(failed)
    }

    pub fn answer_project_offer(&self, id: &WorkspaceId) -> Result<()> {
        let conn = self.conn.lock().map_err(failed)?;
        conn.execute(
            "INSERT OR IGNORE INTO dcc_conversation_offers (workspace_id, answered_at)
             SELECT id, ?2 FROM dcc_workspaces WHERE id = ?1",
            params![id.0, Utc::now().to_rfc3339()],
        )
        .map_err(failed)?;
        Ok(())
    }

    /// Points the conversation from `from` to `to`. False, changing nothing,
    /// once it has a session: the agent's own conversation is bound to the
    /// path it started in.
    pub fn move_conversation(&self, id: &WorkspaceId, from: &Path, to: &Path) -> Result<bool> {
        let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
        let name = to.rsplit(['/', '\\']).next().unwrap_or_default();
        let mut conn = self.conn.lock().map_err(failed)?;
        // Immediate: no session starts between the question and the move.
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(failed)?;
        let started: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM dcc_sessions WHERE workspace_id = ?1)",
                params![id.0],
                |row| row.get(0),
            )
            .map_err(failed)?;
        if started {
            return Ok(false);
        }
        tx.execute(
            "UPDATE dcc_workspaces SET root_path = ?2 WHERE id = ?1 AND root_path = ?3",
            params![id.0, to, from],
        )
        .map_err(failed)?;
        tx.execute(
            "UPDATE dcc_repositories SET id = ?1, root_path = ?1, name = ?2 WHERE root_path = ?3",
            params![to, name, from],
        )
        .map_err(failed)?;
        tx.commit().map_err(failed)?;
        Ok(true)
    }
}
