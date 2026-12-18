//! What left with the copies of the machines' tasks: a task that runs on a
//! paired machine was kept here too (its task, conversation and events,
//! under `dcc-machine://<machine>/…`). Its machine answers for it now, so
//! the copies go, once; the task itself stays where it runs.

use super::*;

/// The tables that said which tasks were copies.
const COPY_TABLES: [&str; 2] = ["dcc_machine_tasks", "dcc_machine_sessions"];

/// On opening the database: a failure is told and tried again next time,
/// never in the way of opening it.
pub(super) fn leave(conn: &mut Connection) {
    match drop_machine_copies(conn) {
        Ok(0) => {}
        Ok(tasks) => eprintln!("[DCC] {tasks} copied machine task(s) left the database"),
        Err(error) => eprintln!("[DCC] the machines' copied tasks stay for now: {error}"),
    }
}

/// Deletes the copied tasks and the tables that followed them. Answers how
/// many tasks left; nothing is done (nor read) once the tables are gone.
fn drop_machine_copies(conn: &mut Connection) -> rusqlite::Result<usize> {
    let kept: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name IN (?1, ?2))",
        params![COPY_TABLES[0], COPY_TABLES[1]],
        |row| row.get(0),
    )?;
    if !kept {
        return Ok(0);
    }
    const COPIES: &str = "SELECT id FROM dcc_workspaces WHERE root_path LIKE 'dcc-machine://%'";
    let transaction = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    transaction.execute_batch(&format!(
        "DELETE FROM dcc_session_search WHERE workspace_id IN ({COPIES});
         DELETE FROM dcc_browser_locations WHERE workspace_id IN ({COPIES});
         DELETE FROM dcc_sessions WHERE workspace_id IN ({COPIES});"
    ))?;
    let tasks = transaction.execute(
        "DELETE FROM dcc_workspaces WHERE root_path LIKE 'dcc-machine://%'",
        [],
    )?;
    for table in COPY_TABLES {
        transaction.execute_batch(&format!("DROP TABLE IF EXISTS {table};"))?;
    }
    transaction.commit()?;
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn the_copies_leave_once_and_this_computers_tasks_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("database.sqlite");
        drop(SqliteSessionRepo::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE dcc_machine_tasks (workspace_id TEXT PRIMARY KEY, machine_id TEXT, session_id TEXT, cursor INTEGER);
             INSERT INTO dcc_machine_tasks VALUES ('w-vps', 'm-1', 's-vps', 3);
             INSERT INTO dcc_workspaces (id, project_id, name, root_path, base_branch, state, created_at, updated_at) VALUES
                ('w-vps', 'p', 'Na VPS', 'dcc-machine://m-1/home/dcc/app', 'main', 'ready', 't', 't'),
                ('w-mac', 'p', 'No Mac', '/Users/me/app', 'main', 'ready', 't', 't');
             INSERT INTO dcc_sessions (id, project_id, workspace_id, provider_id, state, created_at, updated_at) VALUES
                ('s-vps', 'p', 'w-vps', 'codex', 'active', 't', 't'),
                ('s-mac', 'p', 'w-mac', 'codex', 'active', 't', 't');
             INSERT INTO dcc_threads (id, project_id, session_id, title) VALUES
                ('t-vps', 'p', 's-vps', 'x'), ('t-mac', 'p', 's-mac', 'y');
             INSERT INTO dcc_session_events (event_id, session_id, sequence, occurred_at, kind_json) VALUES
                ('e-vps', 's-vps', 1, 't', '{\"type\":\"x\"}'), ('e-mac', 's-mac', 1, 't', '{\"type\":\"x\"}');",
        )
        .unwrap();
        drop(conn);

        drop(SqliteSessionRepo::open(&path).unwrap());
        let mut conn = Connection::open(&path).unwrap();
        for table in [
            "dcc_workspaces",
            "dcc_sessions",
            "dcc_threads",
            "dcc_session_events",
        ] {
            assert_eq!(
                count(&conn, &format!("SELECT COUNT(*) FROM {table}")),
                1,
                "{table}"
            );
        }
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM dcc_sessions WHERE id = 's-mac'"
            ),
            1
        );
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'dcc_machine_%'"
            ),
            0
        );
        assert_eq!(drop_machine_copies(&mut conn).unwrap(), 0, "only once");
    }
}
