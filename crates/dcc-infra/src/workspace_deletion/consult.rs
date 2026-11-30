//! A consultation ("Só consultar", `dcc_core::domain::consult`) leaves
//! nothing behind: deleting its last task removes the project, and
//! removing the project removes the folder DCC cloned it into. Any other
//! project's folder is the person's and always stays.

use std::path::{Path, PathBuf};

use dcc_core::domain::consult::is_consult_root;
use dcc_core::domain::repository::RepositoryId;
use dcc_core::ports::WorkspaceRepo;

use super::{delete_repository_with_workspaces, DeletionRuntime};
use crate::db::{SqliteSessionRepo, SqliteWorkspaceRepo};

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// After a task is deleted: the consultation it was the last task of goes
/// too (its project, then its folder).
pub(super) async fn close_if_last<R: DeletionRuntime>(
    runtime: &R,
    repo: &SqliteWorkspaceRepo,
    session_repo: &SqliteSessionRepo,
    root: &str,
) -> Result<(), String> {
    let Some(home) = home() else {
        return Ok(());
    };
    if !is_consult_root(&home, Path::new(root.trim())) {
        return Ok(());
    }
    let still_used = repo
        .list_workspaces()
        .await
        .map_err(|error| error.to_string())?
        .iter()
        .any(|workspace| workspace.root_path.trim() == root.trim());
    if still_used {
        return Ok(());
    }
    delete_repository_with_workspaces(
        runtime,
        repo,
        session_repo,
        &RepositoryId(root.trim().to_string()),
        runtime.db_path(),
    )
    .await
    .map(drop)
}

/// After a project is removed: its folder, when DCC cloned it for a
/// consultation. Best effort: the project is already gone, and a folder
/// left behind is cloned over (refreshed) next time.
pub(super) fn remove_folder(root: &str) {
    if let Some(home) = home() {
        remove_folder_in(&home, Path::new(root.trim()));
    }
}

fn remove_folder_in(home: &Path, root: &Path) {
    if !is_consult_root(home, root) || !root.exists() {
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(root) {
        eprintln!(
            "[DCC] consultation folder {} stays: {error}",
            root.display()
        );
        return;
    }
    // The owner's folder, once its last repository is gone.
    if let Some(owner) = root.parent() {
        let _ = std::fs::remove_dir(owner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::consult::consults_dir;

    #[test]
    fn only_a_consultation_folder_is_removed() {
        let home = tempfile::tempdir().expect("home");
        let consult = consults_dir(home.path()).join("acme").join("api");
        let sibling = consults_dir(home.path()).join("acme").join("web");
        let own = home.path().join("projetos").join("api");
        for dir in [&consult, &sibling, &own] {
            std::fs::create_dir_all(dir.join("src")).unwrap();
        }

        remove_folder_in(home.path(), &own);
        remove_folder_in(home.path(), &consults_dir(home.path()).join("acme"));
        remove_folder_in(home.path(), &consult);

        assert!(own.exists());
        assert!(!consult.exists());
        assert!(sibling.exists(), "the owner's other repository stays");

        remove_folder_in(home.path(), &sibling);
        assert!(!consults_dir(home.path()).join("acme").exists());
    }
}
