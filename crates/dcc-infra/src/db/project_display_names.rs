//! Every project's name as the app shows it, by id, for what an agent reads
//! about the team. The agents' own homes are left out.

use std::collections::HashMap;

use rusqlite::Connection;

use super::SqliteSessionRepo;

pub fn project_display_names(conn: &Connection) -> rusqlite::Result<HashMap<String, String>> {
    let mut statement = conn.prepare(
        "SELECT project_id, MIN(COALESCE(NULLIF(display_name, ''), name))
         FROM dcc_repositories WHERE project_id NOT LIKE 'dcc-agent-%' GROUP BY project_id",
    )?;
    let names = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect();
    names
}

impl SqliteSessionRepo {
    pub fn project_display_names(&self) -> dcc_core::Result<HashMap<String, String>> {
        let failed = |error: String| dcc_core::CoreError::Repository(error);
        let conn = self
            .conn
            .lock()
            .map_err(|error| failed(error.to_string()))?;
        project_display_names(&conn).map_err(|error| failed(error.to_string()))
    }
}
