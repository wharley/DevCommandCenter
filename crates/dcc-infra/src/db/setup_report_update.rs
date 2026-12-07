//! A step of a task's setup report changed by background work (A3's
//! dependency clone): only the report column is written, inside one lock,
//! so a title or state saved meanwhile is never overwritten.

use super::*;
use dcc_core::domain::workspace::WorkspaceSetupReport;

impl SqliteWorkspaceRepo {
    /// `false` when the task or its report is gone.
    pub fn update_setup_report(
        &self,
        id: &WorkspaceId,
        change: impl FnOnce(&mut WorkspaceSetupReport),
    ) -> Result<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let stored: Option<Option<String>> = conn
            .query_row(
                "SELECT setup_report_json FROM dcc_workspaces WHERE id = ?1",
                params![id.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        let Some(Some(json)) = stored else {
            return Ok(false);
        };
        let Ok(mut report) = serde_json::from_str::<WorkspaceSetupReport>(&json) else {
            return Ok(false);
        };
        change(&mut report);
        let json = to_string(&report)
            .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        conn.execute(
            "UPDATE dcc_workspaces SET setup_report_json = ?1, updated_at = ?2 WHERE id = ?3",
            params![json, Utc::now().to_rfc3339(), id.0],
        )
        .map_err(|error| dcc_core::CoreError::Repository(error.to_string()))?;
        Ok(true)
    }
}
