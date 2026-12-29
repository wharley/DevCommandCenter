//! What the Reviewer keeps of each open pull request
//! (`dcc_core::domain::pr_review::record`): one row per pull request,
//! rewritten by each round and deleted when DCC sees it merged or closed.
//! One DCC never sees closing goes after a month without a review.

use super::*;
use dcc_core::domain::pr_review::record::ReviewRecord;

pub(super) const PR_REVIEW_RECORD_TABLE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dcc_pr_review_records (
    repository TEXT NOT NULL,
    number INTEGER NOT NULL,
    record_json TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (repository, number)
);
"#;

const KEPT_DAYS: i64 = 30;

fn repository_error(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

impl SqliteSessionRepo {
    /// `repository`: `host/owner/name`, in any case. One that no longer
    /// reads counts as none: the next review starts over.
    pub fn pr_review_record(&self, repository: &str, number: u32) -> Result<Option<ReviewRecord>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let json: Option<String> = conn
            .query_row(
                "SELECT record_json FROM dcc_pr_review_records WHERE repository = lower(?1) AND number = ?2",
                params![repository, number],
                |row| row.get(0),
            )
            .optional()
            .map_err(repository_error)?;
        Ok(json.and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub fn keep_pr_review_record(
        &self,
        repository: &str,
        number: u32,
        record: &ReviewRecord,
    ) -> Result<()> {
        let json = to_string(record).map_err(repository_error)?;
        let conn = self.conn.lock().map_err(repository_error)?;
        let now = Utc::now();
        conn.execute(
            "INSERT INTO dcc_pr_review_records (repository, number, record_json, updated_at)
             VALUES (lower(?1), ?2, ?3, ?4)
             ON CONFLICT(repository, number) DO UPDATE SET
                 record_json = excluded.record_json, updated_at = excluded.updated_at",
            params![
                repository,
                number,
                json,
                now.to_rfc3339_opts(SecondsFormat::Millis, true)
            ],
        )
        .map_err(repository_error)?;
        let old = now - chrono::Duration::days(KEPT_DAYS);
        conn.execute(
            "DELETE FROM dcc_pr_review_records WHERE updated_at < ?1",
            params![old.to_rfc3339_opts(SecondsFormat::Millis, true)],
        )
        .map_err(repository_error)?;
        Ok(())
    }

    /// The pull request merged or closed.
    pub fn forget_pr_review_record(&self, repository: &str, number: u32) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "DELETE FROM dcc_pr_review_records WHERE repository = lower(?1) AND number = ?2",
            params![repository, number],
        )
        .map_err(repository_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_lives_with_its_pull_request() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        let record = |head: &str| ReviewRecord {
            head: head.into(),
            ..Default::default()
        };
        let place = "github.com/Acme/App";
        assert_eq!(repo.pr_review_record(place, 7).unwrap(), None);
        repo.keep_pr_review_record(place, 7, &record("one"))
            .unwrap();
        repo.keep_pr_review_record(place, 7, &record("two"))
            .unwrap();
        repo.keep_pr_review_record(place, 8, &record("other"))
            .unwrap();
        let kept = repo.pr_review_record("github.com/acme/app", 7).unwrap();
        assert_eq!(kept, Some(record("two")));
        repo.forget_pr_review_record("github.com/ACME/app", 7)
            .unwrap();
        assert_eq!(repo.pr_review_record(place, 7).unwrap(), None);

        // Nobody reviewed 8 for a month: the next review takes it away.
        repo.conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE dcc_pr_review_records SET updated_at = '2020-01-01T00:00:00.000Z'",
                [],
            )
            .unwrap();
        repo.keep_pr_review_record(place, 9, &record("new"))
            .unwrap();
        assert_eq!(repo.pr_review_record(place, 8).unwrap(), None);
        assert!(repo.pr_review_record(place, 9).unwrap().is_some());
    }
}
