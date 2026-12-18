//! A task started from an issue (A2): which issue, and what the agent reads
//! about it with the first message. One issue per task; an issue may have
//! more than one task ("Começar outra"). The row goes with its task.

use super::*;
use dcc_core::domain::issue_task::IssueLink;

pub(super) const TASK_ISSUE_TABLE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dcc_task_issues (
    workspace_id TEXT PRIMARY KEY NOT NULL,
    url TEXT NOT NULL,
    number INTEGER NOT NULL,
    repository TEXT NOT NULL,
    title TEXT NOT NULL,
    state TEXT NOT NULL,
    context TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (workspace_id) REFERENCES dcc_workspaces(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_dcc_task_issues_url ON dcc_task_issues(url);
"#;

/// A task's issue, with the text the agent reads about it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskIssue {
    pub workspace_id: String,
    pub link: IssueLink,
    pub context: String,
}

fn repository_error(error: impl ToString) -> dcc_core::CoreError {
    dcc_core::CoreError::Repository(error.to_string())
}

fn task_issue(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskIssue> {
    Ok(TaskIssue {
        workspace_id: row.get(0)?,
        link: IssueLink {
            url: row.get(1)?,
            number: row.get(2)?,
            repository: row.get(3)?,
            title: row.get(4)?,
            state: row.get(5)?,
        },
        context: row.get(6)?,
    })
}

const COLUMNS: &str = "workspace_id, url, number, repository, title, state, context";

impl SqliteSessionRepo {
    /// Ties the task to its issue.
    pub fn link_task_issue(
        &self,
        workspace_id: &WorkspaceId,
        link: &IssueLink,
        context: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        conn.execute(
            "INSERT OR REPLACE INTO dcc_task_issues (workspace_id, url, number, repository, title, state, context, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                workspace_id.0,
                link.url,
                link.number,
                link.repository,
                link.title,
                link.state,
                context,
                now
            ],
        )
        .map_err(repository_error)?;
        Ok(())
    }

    /// The task's issue, when it came from one.
    pub fn task_issue(&self, workspace_id: &str) -> Result<Option<TaskIssue>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.query_row(
            &format!("SELECT {COLUMNS} FROM dcc_task_issues WHERE workspace_id = ?1"),
            params![workspace_id],
            task_issue,
        )
        .optional()
        .map_err(repository_error)
    }

    /// Every task tied to an issue, newest first: the hub's "Abrir tarefa"
    /// and the sidebar's "Issue #N".
    pub fn task_issues(&self) -> Result<Vec<TaskIssue>> {
        let conn = self.conn.lock().map_err(repository_error)?;
        let mut statement = conn
            .prepare(&format!(
                "SELECT {COLUMNS} FROM dcc_task_issues ORDER BY created_at DESC"
            ))
            .map_err(repository_error)?;
        let rows = statement
            .query_map([], task_issue)
            .map_err(repository_error)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(repository_error)?;
        Ok(rows)
    }

    /// The issue's title and state as last read, on every task tied to it.
    pub fn update_task_issue(&self, url: &str, title: &str, state: &str) -> Result<()> {
        let conn = self.conn.lock().map_err(repository_error)?;
        conn.execute(
            "UPDATE dcc_task_issues SET title = ?2, state = ?3 WHERE url = ?1",
            params![url, title, state],
        )
        .map_err(repository_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> IssueLink {
        IssueLink {
            url: "https://github.com/acme/loja/issues/142".into(),
            number: 142,
            repository: "acme/loja".into(),
            title: "Frete grátis".into(),
            state: "open".into(),
        }
    }

    #[test]
    fn a_task_keeps_its_issue_and_loses_it_with_the_task() {
        let repo = SqliteSessionRepo::from_connection(Arc::new(Mutex::new(
            Connection::open_in_memory().unwrap(),
        )))
        .unwrap();
        {
            let conn = repo.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO dcc_workspaces (id, project_id, root_path, base_branch, state, created_at, updated_at) VALUES ('w-issue', 'p', '/w', 'main', 'active', '1', '1')",
                [],
            )
            .unwrap();
        }
        let workspace = WorkspaceId("w-issue".into());
        repo.link_task_issue(&workspace, &link(), "contexto").unwrap();
        let found = repo.task_issue("w-issue").unwrap().unwrap();
        assert_eq!(found.link.number, 142);
        assert_eq!(found.context, "contexto");
        assert_eq!(repo.task_issues().unwrap().len(), 1);

        repo.update_task_issue(&link().url, "Frete grátis com cupom", "closed")
            .unwrap();
        let found = repo.task_issue("w-issue").unwrap().unwrap();
        assert_eq!(found.link.state, "closed");
        assert_eq!(found.link.title, "Frete grátis com cupom");

        {
            let conn = repo.conn.lock().unwrap();
            conn.execute("DELETE FROM dcc_workspaces WHERE id = 'w-issue'", [])
                .unwrap();
        }
        assert!(repo.task_issue("w-issue").unwrap().is_none());
    }
}
