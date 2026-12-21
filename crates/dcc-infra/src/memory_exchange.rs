//! What one computer's memory gives another's: the person's prompts and the
//! agents' answers of a project, read from ai-memory's own database (its API
//! lists none) and stored on the other side as DCC stores its own turns.
//! ai-memory hid the secrets it knows when it stored them, and does it again
//! on the other side.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::ai_memory::{AiMemoryClient, AiMemoryConfig, AiMemoryHookEvent};

/// The most one slice carries; ai-memory takes 256 events at a time.
const MAX_ITEMS: usize = 200;
const MAX_BYTES: usize = 256 * 1024;

const PROMPT: &str = "user-prompt";
const MESSAGE: &str = "notification";

/// Something said in a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub session: String,
    pub agent: String,
    /// `user-prompt` or `notification`, as ai-memory names them.
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub source: Option<String>,
    pub at: String,
}

impl Said {
    /// The same on every computer: what was said, in which conversation.
    pub fn key(&self) -> String {
        let mut digest = Sha256::new();
        for part in [&self.session, &self.kind, &self.text] {
            digest.update(part.len().to_be_bytes());
            digest.update(part.as_bytes());
        }
        let hex: String = digest.finalize()[..20]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("said-{hex}")
    }

    fn event(&self) -> AiMemoryHookEvent {
        let field = if self.kind == PROMPT {
            "prompt"
        } else {
            "message"
        };
        AiMemoryHookEvent {
            event: self.kind.clone(),
            agent: self.agent.clone(),
            session_id: self.session.clone(),
            cwd: None,
            body: json!({ field: self.text, "occurred_at": self.at }),
            ingest_key: self.key(),
            source_event: self.source.clone(),
        }
    }
}

/// What a memory has after a point, a piece at a time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slice {
    /// Which memory this is: empty when it has nothing of the project, and
    /// another one after it was started over.
    pub memory: String,
    pub said: Vec<Said>,
    /// Where the next slice starts.
    pub next: String,
    pub more: bool,
}

/// The database of the ai-memory DCC runs here, if it runs one.
pub fn own_database() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("DCC_AI_MEMORY_DATA_DIR")?).join("db/memory.sqlite");
    path.is_file().then_some(path)
}

fn open(database: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_secs(2))?;
    Ok(conn)
}

/// The project's place in ai-memory's database.
fn project_id(conn: &Connection, config: &AiMemoryConfig) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.query_row(
        "SELECT p.id FROM projects p JOIN workspaces w ON w.id = p.workspace_id
          WHERE w.name = ?1 AND p.name = ?2",
        params![config.workspace, config.project],
        |row| row.get(0),
    )
    .optional()
}

/// What the project's memory has after `after`, the oldest there first.
/// ai-memory numbers what it stores in order, whenever it was said, so what
/// arrives late is still after.
pub fn slice(database: &Path, config: &AiMemoryConfig, after: &str) -> Result<Slice, String> {
    let from = unhex(after).ok_or("unexpected point in the memory")?;
    read_slice(database, config, after, &from).map_err(|error| error.to_string())
}

fn read_slice(
    database: &Path,
    config: &AiMemoryConfig,
    after: &str,
    from: &[u8],
) -> rusqlite::Result<Slice> {
    let conn = open(database)?;
    let mut slice = Slice {
        next: after.to_string(),
        ..Default::default()
    };
    let Some(project) = project_id(&conn, config)? else {
        return Ok(slice);
    };
    slice.memory = hex(&project);
    // `+` keeps the project's index out: what is new is a short range of ids.
    let mut statement = conn.prepare(
        "SELECT o.id, o.session_id, s.agent_kind, o.kind, o.body, o.source_event, o.created_at
           FROM observations o JOIN sessions s ON s.id = o.session_id
          WHERE +o.project_id = ?1 AND o.kind IN (?2, ?3) AND o.id > ?4
          ORDER BY o.id LIMIT ?5",
    )?;
    let mut rows = statement.query(params![
        project,
        PROMPT,
        MESSAGE,
        from,
        i64::try_from(MAX_ITEMS).unwrap_or(i64::MAX)
    ])?;
    let (mut read, mut bytes) = (0, 0);
    let mut seen = HashSet::new();
    while let Some(row) = rows.next()? {
        let text: String = row.get(4)?;
        if bytes > 0 && bytes + text.len() > MAX_BYTES {
            slice.more = true;
            break;
        }
        read += 1;
        bytes += text.len();
        slice.next = hex(&row.get::<_, Vec<u8>>(0)?);
        let session: Vec<u8> = row.get(1)?;
        let at = DateTime::<Utc>::from_timestamp_micros(row.get(6)?);
        let (Ok(session), Some(at)) = (Uuid::from_slice(&session), at) else {
            continue;
        };
        let said = Said {
            session: session.to_string(),
            agent: row.get(2)?,
            kind: row.get(3)?,
            text,
            source: row.get(5)?,
            at: at.to_rfc3339_opts(SecondsFormat::Micros, true),
        };
        // A conversation DCC sent twice up to 0.3.27 is stored twice.
        if !said.text.trim().is_empty() && seen.insert(said.key()) {
            slice.said.push(said);
        }
    }
    slice.more |= read == MAX_ITEMS;
    Ok(slice)
}

/// What of `said` the project's memory does not have, and the keys of the
/// rest as it is stored here: ai-memory may hide a secret in a text that an
/// older one had kept, so what was said is also known by its instant.
pub fn compare(
    database: &Path,
    config: &AiMemoryConfig,
    said: Vec<Said>,
) -> Result<(Vec<Said>, Vec<String>), String> {
    let read = || -> rusqlite::Result<(Vec<Said>, Vec<String>)> {
        let conn = open(database)?;
        let Some(project) = project_id(&conn, config)? else {
            return Ok((said, Vec::new()));
        };
        let mut known = conn.prepare(
            "SELECT body FROM observations
              WHERE session_id = ?1 AND project_id = ?2 AND kind = ?3
                AND (body = ?4 OR created_at = ?5) LIMIT 1",
        )?;
        let (mut left, mut keys) = (Vec::new(), Vec::new());
        for item in said {
            let (Ok(session), Ok(at)) = (
                Uuid::parse_str(&item.session),
                DateTime::parse_from_rfc3339(&item.at),
            ) else {
                continue;
            };
            let place = params![
                session.as_bytes(),
                project,
                item.kind,
                item.text,
                at.timestamp_micros()
            ];
            match known.query_row(place, |row| row.get(0)).optional()? {
                Some(text) => keys.push(Said { text, ..item }.key()),
                None => left.push(item),
            }
        }
        Ok((left, keys))
    };
    read().map_err(|error| error.to_string())
}

/// Stores what came from another computer, each at the time it was said.
pub async fn store(config: AiMemoryConfig, said: &[Said]) -> Result<(), String> {
    if let Some(other) = said
        .iter()
        .find(|said| said.kind != PROMPT && said.kind != MESSAGE)
    {
        return Err(format!("unexpected kind {}", other.kind));
    }
    let client = AiMemoryClient::new(config.with_timeout(Duration::from_secs(30)))
        .map_err(|error| error.to_string())?;
    let events: Vec<AiMemoryHookEvent> = said.iter().map(Said::event).collect();
    for chunk in events.chunks(MAX_ITEMS) {
        let ack = client
            .ingest_batch(chunk)
            .await
            .map_err(|error| error.to_string())?;
        if let Some(index) = ack.failed_index {
            return Err(format!("ai-memory stopped at event {index}"));
        }
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: Uuid = Uuid::from_u128(7);

    /// The tables of ai-memory this reads, as 3.4.7 has them.
    fn memory() -> (tempfile::TempDir, PathBuf, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memory.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE workspaces (id BLOB PRIMARY KEY, name TEXT);
             CREATE TABLE projects (id BLOB PRIMARY KEY, workspace_id BLOB, name TEXT);
             CREATE TABLE sessions (id BLOB PRIMARY KEY, agent_kind TEXT);
             CREATE TABLE observations (id BLOB PRIMARY KEY, session_id BLOB, project_id BLOB,
                 kind TEXT, body TEXT, source_event TEXT, created_at INTEGER);
             INSERT INTO workspaces VALUES (x'01', 'w');
             INSERT INTO projects VALUES (x'AB', x'01', 'p'), (x'CD', x'01', 'other');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions VALUES (?1, 'codex')",
            params![SESSION.as_bytes()],
        )
        .unwrap();
        (dir, path, conn)
    }

    fn add(conn: &Connection, id: u32, project: u8, kind: &str, text: &str, at: i64) {
        conn.execute(
            "INSERT INTO observations VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)",
            params![
                id.to_be_bytes().as_slice(),
                SESSION.as_bytes(),
                [project].as_slice(),
                kind,
                text,
                at
            ],
        )
        .unwrap();
    }

    fn config() -> AiMemoryConfig {
        AiMemoryConfig::new("http://127.0.0.1:1", "w", "p")
    }

    fn texts(slice: &Slice) -> Vec<&str> {
        slice.said.iter().map(|said| said.text.as_str()).collect()
    }

    #[test]
    fn a_slice_has_only_what_was_said_in_the_project_after_the_point() {
        let (_dir, path, conn) = memory();
        assert_eq!(slice(&path, &config(), "").unwrap().said, []);
        add(&conn, 1, 0xAB, "session-start", "", 5);
        add(
            &conn,
            2,
            0xAB,
            PROMPT,
            "Calcular o frete",
            1_700_000_000_000_001,
        );
        add(
            &conn,
            3,
            0xAB,
            PROMPT,
            "Calcular o frete",
            1_700_000_000_000_002,
        );
        add(&conn, 4, 0xCD, PROMPT, "De outro projeto", 5);
        add(&conn, 5, 0xAB, MESSAGE, "Pronto", 4);

        let first = slice(&path, &config(), "").unwrap();
        assert_eq!(texts(&first), ["Calcular o frete", "Pronto"]);
        assert_eq!(first.said[0].at, "2023-11-14T22:13:20.000001Z");
        assert_eq!(first.said[0].session, SESSION.to_string());
        assert_eq!((first.memory.as_str(), first.more), ("AB", false));

        add(&conn, 6, 0xAB, PROMPT, "Agora o prazo", 1);
        let then = slice(&path, &config(), &first.next).unwrap();
        assert_eq!(texts(&then), ["Agora o prazo"]);
        let nothing = slice(&path, &config(), &then.next).unwrap();
        assert_eq!((nothing.said.len(), nothing.next), (0, then.next));
        assert!(slice(&path, &config(), "xyz").is_err());
    }

    #[test]
    fn a_long_history_goes_in_pieces_without_losing_any() {
        let (_dir, path, conn) = memory();
        for id in 0..450 {
            add(&conn, id, 0xAB, PROMPT, &format!("mensagem {id}"), 1);
        }
        add(&conn, 450, 0xAB, PROMPT, &"a".repeat(MAX_BYTES), 1);
        add(&conn, 451, 0xAB, PROMPT, &"b".repeat(MAX_BYTES), 1);
        let (mut after, mut all, mut pieces) = (String::new(), 0, 0);
        loop {
            let slice = slice(&path, &config(), &after).unwrap();
            all += slice.said.len();
            pieces += 1;
            after = slice.next;
            if !slice.more {
                break;
            }
        }
        assert_eq!((all, pieces), (452, 5));
    }

    #[test]
    fn what_is_already_there_is_not_stored_again() {
        let (_dir, path, conn) = memory();
        add(&conn, 1, 0xAB, PROMPT, "Calcular o frete", 1);
        let mut said = slice(&path, &config(), "").unwrap().said;
        said.push(Said {
            text: "Agora o prazo".into(),
            ..said[0].clone()
        });
        said[1].at = "2026-01-01T00:00:00Z".into();
        // The same message, from a memory that had kept its secret.
        said.push(Said {
            text: "Calcular o frete com a chave".into(),
            ..said[0].clone()
        });
        let (left, keys) = compare(&path, &config(), said.clone()).unwrap();
        assert_eq!(left, [said[1].clone()]);
        assert_eq!(keys, [said[0].key(), said[0].key()]);
    }

    #[test]
    fn the_key_is_of_what_was_said_not_of_when() {
        let said = Said {
            session: "s".into(),
            agent: "codex".into(),
            kind: PROMPT.into(),
            text: "Oi".into(),
            source: None,
            at: "2026-01-01T00:00:00Z".into(),
        };
        let later = Said {
            at: "2026-02-01T00:00:00Z".into(),
            ..said.clone()
        };
        assert_eq!(said.key(), later.key());
        assert!(said.key().len() <= 64);
        let other = Said {
            session: "t".into(),
            ..said.clone()
        };
        assert_ne!(said.key(), other.key());
    }
}
