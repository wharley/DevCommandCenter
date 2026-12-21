//! How far the memory of each project went to and came from each other
//! computer (`crate::memory_exchange`), and what came from which, so it is
//! not sent back there.

use super::*;

pub(super) const MEMORY_EXCHANGE_TABLE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dcc_memory_exchange (
    machine_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    sent TEXT NOT NULL,
    received TEXT NOT NULL,
    memory_here TEXT NOT NULL,
    memory_there TEXT NOT NULL,
    PRIMARY KEY (machine_id, project_id)
);
CREATE TABLE IF NOT EXISTS dcc_memory_from_peer (
    peer TEXT NOT NULL,
    project_id TEXT NOT NULL,
    key TEXT NOT NULL,
    PRIMARY KEY (peer, project_id, key)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS dcc_memory_kept_apart (
    machine_id TEXT PRIMARY KEY
) WITHOUT ROWID;
"#;

/// Where the exchange of a project with a machine is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryExchange {
    /// The last of this memory the machine has.
    pub sent: String,
    /// The last of the machine's memory this one has.
    pub received: String,
    /// Which memories the two are (`memory_exchange::Slice::memory`).
    pub here: String,
    pub there: String,
}

fn repository_error(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

impl SqliteSessionRepo {
    pub fn memory_exchange(&self, machine: &str, project: &str) -> Result<MemoryExchange> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.query_row(
            "SELECT sent, received, memory_here, memory_there FROM dcc_memory_exchange
              WHERE machine_id = ?1 AND project_id = ?2",
            params![machine, project],
            |row| {
                Ok(MemoryExchange {
                    sent: row.get(0)?,
                    received: row.get(1)?,
                    here: row.get(2)?,
                    there: row.get(3)?,
                })
            },
        )
        .optional()
        .map(Option::unwrap_or_default)
        .map_err(repository_error)
    }

    pub fn save_memory_exchange(
        &self,
        machine: &str,
        project: &str,
        at: &MemoryExchange,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "INSERT OR REPLACE INTO dcc_memory_exchange
                 (machine_id, project_id, sent, received, memory_here, memory_there)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![machine, project, at.sent, at.received, at.here, at.there],
        )
        .map_err(repository_error)?;
        Ok(())
    }

    /// Whether the person turned the exchange with a machine off.
    pub fn is_memory_kept_apart(&self, machine: &str) -> Result<bool> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.prepare_cached("SELECT 1 FROM dcc_memory_kept_apart WHERE machine_id = ?1")
            .and_then(|mut off| off.exists(params![machine]))
            .map_err(repository_error)
    }

    pub fn keep_memory_apart(&self, machine: &str, apart: bool) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let sql = if apart {
            "INSERT OR IGNORE INTO dcc_memory_kept_apart (machine_id) VALUES (?1)"
        } else {
            "DELETE FROM dcc_memory_kept_apart WHERE machine_id = ?1"
        };
        conn.execute(sql, params![machine])
            .map_err(repository_error)?;
        Ok(())
    }

    /// Keeps that these came from `peer`.
    pub fn mark_memory_from_peer(&self, peer: &str, project: &str, keys: &[String]) -> Result<()> {
        let mut conn = self.conn.lock().map_err(repository_error)?;
        let tx = conn.transaction().map_err(repository_error)?;
        for key in keys {
            tx.execute(
                "INSERT OR IGNORE INTO dcc_memory_from_peer (peer, project_id, key)
                 VALUES (?1, ?2, ?3)",
                params![peer, project, key],
            )
            .map_err(repository_error)?;
        }
        tx.commit().map_err(repository_error)
    }

    pub fn is_memory_from_peer(&self, peer: &str, project: &str, key: &str) -> Result<bool> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.prepare_cached(
            "SELECT 1 FROM dcc_memory_from_peer WHERE peer = ?1 AND project_id = ?2 AND key = ?3",
        )
        .and_then(|mut known| known.exists(params![peer, project, key]))
        .map_err(repository_error)
    }

    /// `peer` started its memory over: what came from it may go back.
    pub fn forget_memory_from_peer(&self, peer: &str, project: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "DELETE FROM dcc_memory_from_peer WHERE peer = ?1 AND project_id = ?2",
            params![peer, project],
        )
        .map_err(repository_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_machine_and_project_has_its_own_place() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let at = MemoryExchange {
            sent: "05".into(),
            received: "03".into(),
            here: "AB".into(),
            there: "CD".into(),
        };
        repo.save_memory_exchange("m", "p", &at).unwrap();
        assert_eq!(repo.memory_exchange("m", "p").unwrap(), at);
        assert_eq!(repo.memory_exchange("m", "q").unwrap(), Default::default());

        repo.mark_memory_from_peer("m", "p", &["k".into(), "k".into()])
            .unwrap();
        assert!(repo.is_memory_from_peer("m", "p", "k").unwrap());
        assert!(!repo.is_memory_from_peer("n", "p", "k").unwrap());
        repo.forget_memory_from_peer("m", "p").unwrap();
        assert!(!repo.is_memory_from_peer("m", "p", "k").unwrap());

        repo.keep_memory_apart("m", true).unwrap();
        repo.keep_memory_apart("m", true).unwrap();
        assert!(repo.is_memory_kept_apart("m").unwrap());
        assert!(!repo.is_memory_kept_apart("n").unwrap());
        repo.keep_memory_apart("m", false).unwrap();
        assert!(!repo.is_memory_kept_apart("m").unwrap());
        // Where it stopped is where it goes on.
        assert_eq!(repo.memory_exchange("m", "p").unwrap(), at);
    }
}
