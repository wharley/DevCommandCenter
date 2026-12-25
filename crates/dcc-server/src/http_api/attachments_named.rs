//! Which conversation names each file of the attachments' folder, read from
//! the messages: what the composer and a phone save there comes without a
//! conversation, and one deleted may have shared its files with another (a
//! child task, an agent's room).

use std::collections::{HashMap, HashSet};

use dcc_infra::attachment_folder::{self, named_in};

use super::*;

/// A waiting prompt or a draft is small; a file larger than this is neither.
const MAX_WAITING_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct Names {
    /// The conversations that name each file, by its id.
    pub by: HashMap<String, Vec<String>>,
    /// Named by something not sent yet: a draft, a routine, a task on its
    /// way.
    pub waiting: HashSet<String>,
}

/// Reads who names what. A file a message still has in the temp folder comes
/// into the attachments' folder on the way.
pub(super) fn read(db_path: &FsPath) -> rusqlite::Result<Names> {
    let mut names = Names::default();
    let conn = open(db_path)?;
    let root = attachment_folder::root();
    let mut said = conn.prepare(
        "SELECT session_id, kind_json FROM dcc_session_events
         WHERE (kind_json LIKE '%/attachments/%' OR kind_json LIKE '%/dcc_img_%'
                OR kind_json LIKE '%/dcc_file_%')
           AND json_extract(kind_json, '$.type')
               IN ('turn_started', 'turn_steered', 'turn_queued')",
    )?;
    let mut rows = said.query([])?;
    while let Some(row) = rows.next()? {
        let session: String = row.get(0)?;
        let named = named_in(&row.get::<_, String>(1)?);
        if let Some(root) = &root {
            for path in &named.temp {
                attachment_folder::bring_in(root, path);
            }
        }
        for id in named.ids {
            let by = names.by.entry(id).or_default();
            if !by.contains(&session) {
                by.push(session.clone());
            }
        }
    }
    let routines: Vec<String> = conn
        .prepare("SELECT prompt FROM dcc_agent_routines")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for text in routines.into_iter().chain(waiting_files(db_path)) {
        names.waiting.extend(named_in(&text).ids);
    }
    Ok(names)
}

pub(super) fn open(db_path: &FsPath) -> rusqlite::Result<rusqlite::Connection> {
    let conn =
        rusqlite::Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(conn)
}

/// The app's own `.json` files, next to the database: the drafts, and what
/// waits for its turn in a room.
fn waiting_files(db_path: &FsPath) -> Vec<String> {
    let Some(folder) = db_path.parent() else {
        return Vec::new();
    };
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .filter(|path| (path.metadata()).is_ok_and(|about| about.len() <= MAX_WAITING_BYTES))
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_file_is_of_the_conversations_whose_messages_name_it() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("database.sqlite");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE dcc_session_events (session_id TEXT, kind_json TEXT);
             CREATE TABLE dcc_agent_routines (prompt TEXT);",
        )
        .unwrap();
        let said = |session: &str, kind: &str, text: String| {
            conn.execute(
                "INSERT INTO dcc_session_events VALUES (?1, ?2)",
                [
                    session,
                    &json!({ "type": kind, "prompt": text }).to_string(),
                ],
            )
            .unwrap();
        };
        let named = |id: &str| format!("veja @/h/.dcc/attachments/{id}/a.png");
        said("s-1", "turn_started", named(ID));
        said("s-1", "turn_steered", named(ID));
        said("s-2", "turn_queued", named(ID));
        // What a tool printed is nobody's attachment.
        let printed = ID.replace('0', "a");
        said("s-3", "turn_tool_call_completed", named(&printed));
        let draft = ID.replace('0', "b");
        std::fs::write(
            dir.path().join("composer-drafts.json"),
            json!({ "s-1": named(&draft) }).to_string(),
        )
        .unwrap();
        let routine = ID.replace('0', "c");
        conn.execute(
            "INSERT INTO dcc_agent_routines VALUES (?1)",
            [named(&routine)],
        )
        .unwrap();

        let names = read(&db_path).unwrap();
        assert_eq!(names.by.len(), 1, "{names:?}");
        assert_eq!(names.by[ID], ["s-1", "s-2"]);
        assert_eq!(names.waiting, HashSet::from([draft, routine]));
        // A database that does not answer says nothing, never "nobody".
        assert!(read(&dir.path().join("missing.sqlite")).is_err());
    }
}
