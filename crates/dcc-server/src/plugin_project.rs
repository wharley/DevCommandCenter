//! The DCC project of the folder a host (Claude Code or Codex with the DCC
//! plugin) opened: the folder's Git main checkout and what DCC's database
//! already knows, read only. A person without DCC has no database yet, and
//! the folder still gets the id DCC would give it.

use std::path::{Path, PathBuf};
use std::process::Command;

use dcc_core::domain::folder_project::{
    resolve_folder_project, FolderProject, KnownCheckout, KnownProject,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

/// The database the backend keeps its projects and tasks in.
pub fn default_db_path() -> PathBuf {
    crate::daemon_client::default_app_data_dir().join("database.sqlite")
}

pub fn folder_project(cwd: &Path, db_path: &Path) -> FolderProject {
    let raw = cwd.to_string_lossy().to_string();
    let resolved = std::fs::canonicalize(cwd)
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|_| raw.clone());
    let (projects, checkouts) = known(db_path);
    resolve_folder_project(
        &[raw.as_str(), resolved.as_str()],
        git_main_root(cwd).as_deref(),
        &projects,
        &checkouts,
    )
}

pub fn folder_project_json(project: &FolderProject) -> Value {
    json!({
        "projectId": project.project_id,
        "rootPath": project.root_path,
        "registered": project.registered,
    })
}

/// The checkout `cwd` is in (a linked worktree is its own), when it is in one.
pub fn git_toplevel(cwd: &Path) -> Option<String> {
    git_rev_parse(cwd, "--show-toplevel")
}

/// The main checkout of the repository `cwd` is in: the folder holding the
/// common `.git`, so a linked worktree answers with the folder it came from.
fn git_main_root(cwd: &Path) -> Option<String> {
    let common = git_rev_parse(cwd, "--git-common-dir")?;
    let common = Path::new(&common);
    (common.file_name()? == ".git")
        .then(|| {
            common
                .parent()
                .map(|root| root.to_string_lossy().to_string())
        })
        .flatten()
}

fn git_rev_parse(cwd: &Path, what: &str) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--path-format=absolute", what])
        // A host's hook may run with these set for another repository.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .ok()?;
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !path.is_empty()).then_some(path)
}

/// The person's projects and DCC tasks' checkouts; none when there is no
/// database (DCC never ran here) or it cannot be read.
fn known(db_path: &Path) -> (Vec<KnownProject>, Vec<KnownCheckout>) {
    let Ok(conn) = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return (Vec::new(), Vec::new());
    };
    let projects = rows(
        &conn,
        // Agents' homes are not the person's projects.
        "SELECT project_id, root_path FROM dcc_repositories
         WHERE project_id NOT LIKE 'dcc-agent-%'",
        |row| {
            Ok(KnownProject {
                project_id: row.get(0)?,
                root_path: row.get(1)?,
            })
        },
    );
    let checkouts = rows(
        &conn,
        "SELECT project_id, root_path, worktree_path FROM dcc_workspaces
         WHERE worktree_path IS NOT NULL AND worktree_path != ''
           AND project_id NOT LIKE 'dcc-agent-%'",
        |row| {
            Ok(KnownCheckout {
                project_id: row.get(0)?,
                root_path: row.get(1)?,
                checkout_path: row.get(2)?,
            })
        },
    );
    (projects, checkouts)
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    conn.prepare(sql)
        .and_then(|mut statement| {
            statement
                .query_map([], map)?
                .collect::<rusqlite::Result<Vec<T>>>()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .expect("git");
        assert!(status.status.success(), "{args:?}: {status:?}");
    }

    fn repo(root: &Path) {
        std::fs::create_dir_all(root.join("src")).unwrap();
        git(root, &["init", "-q", "-b", "main"]);
        git(
            root,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
        );
    }

    fn database(path: &Path, project_root: &Path, checkout: &Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE dcc_repositories (project_id TEXT, root_path TEXT);
             CREATE TABLE dcc_workspaces (project_id TEXT, root_path TEXT, worktree_path TEXT);",
        )
        .unwrap();
        let root = project_root.to_string_lossy();
        conn.execute(
            "INSERT INTO dcc_repositories VALUES ('ideia-1', ?1), ('dcc-agent-x', ?1)",
            [root.as_ref()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dcc_workspaces VALUES ('ideia-1', ?1, ?2)",
            [root.as_ref(), checkout.to_string_lossy().as_ref()],
        )
        .unwrap();
    }

    #[test]
    fn without_dcc_the_folder_gets_the_id_dcc_would_give() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap().join("Meu App");
        repo(&root);
        let found = folder_project(&root.join("src"), &dir.path().join("missing.sqlite"));
        assert_eq!(found.project_id, "meu-app");
        assert_eq!(found.root_path, root.to_string_lossy());
        assert!(!found.registered);
    }

    #[test]
    fn a_known_project_and_its_worktrees_answer_with_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let root = base.join("cmdori");
        repo(&root);
        let task_checkout = base.join(".dcc-worktrees/main-1");
        let own_worktree = base.join("cmdori-fix");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "t1",
                &task_checkout.to_string_lossy(),
            ],
        );
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "t2",
                &own_worktree.to_string_lossy(),
            ],
        );
        let db = base.join("database.sqlite");
        database(&db, &root, &task_checkout);

        for folder in [root.join("src"), task_checkout.clone(), own_worktree] {
            let found = folder_project(&folder, &db);
            assert_eq!(found.project_id, "ideia-1", "{folder:?}");
            assert_eq!(found.root_path, root.to_string_lossy(), "{folder:?}");
            assert!(found.registered);
        }
    }
}
