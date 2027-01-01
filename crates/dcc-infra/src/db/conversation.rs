//! Moving a conversation without a project to another folder
//! (`conversation_folder::name_after`): its task and its project know the
//! folder by its path, the project also as its id.

use std::path::Path;

use super::*;

impl SqliteWorkspaceRepo {
    /// Points the conversation from `from` to `to`. False, changing nothing,
    /// once it has a session: the agent's own conversation is bound to the
    /// path it started in.
    pub fn move_conversation(&self, id: &WorkspaceId, from: &Path, to: &Path) -> Result<bool> {
        let failed = |error: rusqlite::Error| dcc_core::CoreError::Repository(error.to_string());
        let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
        let name = to.rsplit(['/', '\\']).next().unwrap_or_default();
        let mut conn = self
            .conn
            .lock()
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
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
