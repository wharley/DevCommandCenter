//! Deleting a conversation without a project (`dcc_core::domain::
//! no_project`): its hidden project goes with it. The folder goes only when
//! it has no file, or when the person ticked that the files go too; files
//! are never lost in silence.

use std::path::Path;

use dcc_core::domain::no_project::is_conversation;
use dcc_core::domain::repository::RepositoryId;
use dcc_core::domain::workspace::{Workspace, WorkspaceId};

use super::project::delete_repository_with_workspaces;
use super::DeletionRuntime;
use crate::conversation_folder;
use crate::db::{SqliteSessionRepo, SqliteWorkspaceRepo};

/// An agent is working in the conversation.
pub const CONVERSATION_BUSY: &str = "conversation_busy";

/// Unlike a task, a conversation is deleted straight from the list, so an
/// agent may still be at work in it.
pub(super) async fn refuse_while_working<R: DeletionRuntime>(
    runtime: &R,
    workspace: &Workspace,
) -> Result<(), String> {
    if !is_conversation(&workspace.project_id.0) {
        return Ok(());
    }
    let id: &WorkspaceId = &workspace.id;
    if runtime.any_running(std::slice::from_ref(id)).await? {
        return Err(CONVERSATION_BUSY.to_string());
    }
    Ok(())
}

/// After its task is gone.
pub(super) async fn close<R: DeletionRuntime>(
    runtime: &R,
    repo: &SqliteWorkspaceRepo,
    session_repo: &SqliteSessionRepo,
    workspace: &Workspace,
    delete_files: bool,
) -> Result<(), String> {
    if !is_conversation(&workspace.project_id.0) {
        return Ok(());
    }
    let home = conversation_folder::home()?;
    close_in(&home, runtime, repo, session_repo, workspace, delete_files).await
}

async fn close_in<R: DeletionRuntime>(
    home: &Path,
    runtime: &R,
    repo: &SqliteWorkspaceRepo,
    session_repo: &SqliteSessionRepo,
    workspace: &Workspace,
    delete_files: bool,
) -> Result<(), String> {
    let root = workspace.root_path.trim();
    delete_repository_with_workspaces(runtime, repo, session_repo, &RepositoryId(root.into()))
        .await?;
    if delete_files {
        conversation_folder::remove(home, Path::new(root))
    } else {
        conversation_folder::remove_if_empty(home, Path::new(root));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use dcc_core::ports::{RepositoryRepo, WorkspaceRepo};
    use futures::executor::block_on;

    use super::super::project::tests::Fake;
    use super::super::{delete_workspace, DeleteTaskRequest};
    use super::*;
    use crate::conversation_folder::{create, tests::stored};

    struct Fixture {
        home: tempfile::TempDir,
        runtime: Fake,
        repo: SqliteWorkspaceRepo,
        sessions: SqliteSessionRepo,
    }

    impl Fixture {
        fn new(running: &[&str]) -> Self {
            let home = tempfile::tempdir().unwrap();
            let db = home.path().join("dcc.sqlite");
            Self {
                repo: SqliteWorkspaceRepo::open(&db).unwrap(),
                sessions: SqliteSessionRepo::open(&db).unwrap(),
                runtime: Fake::at(db, running),
                home,
            }
        }

        fn conversation(&self, id: &str, file: Option<&str>) -> Workspace {
            let root = create(self.home.path(), id, "Planilha de custos").unwrap();
            if let Some(file) = file {
                std::fs::write(root.join(file), "a;b").unwrap();
            }
            let id = stored(&self.repo, &root, id);
            block_on(self.repo.get_workspace(&id)).unwrap().unwrap()
        }

        fn close(&self, workspace: &Workspace, delete_files: bool) {
            block_on(close_in(
                self.home.path(),
                &self.runtime,
                &self.repo,
                &self.sessions,
                workspace,
                delete_files,
            ))
            .unwrap();
        }
    }

    #[test]
    fn its_files_stay_unless_asked_and_its_hidden_project_goes() {
        let fixture = Fixture::new(&[]);
        let empty = fixture.conversation("vazia", None);
        let kept = fixture.conversation("fica", Some("custos.csv"));
        let gone = fixture.conversation("some", Some("custos.csv"));

        fixture.close(&empty, false);
        fixture.close(&kept, false);
        fixture.close(&gone, true);

        assert!(!Path::new(&empty.root_path).exists());
        assert!(Path::new(&kept.root_path).join("custos.csv").exists());
        assert!(!Path::new(&gone.root_path).exists());
        assert!(block_on(fixture.repo.list_repositories())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_conversation_at_work_is_not_deleted() {
        let fixture = Fixture::new(&["w-ativa"]);
        let workspace = fixture.conversation("ativa", None);
        let refused = block_on(delete_workspace(
            &fixture.runtime,
            DeleteTaskRequest {
                workspace_id: workspace.id.0.clone(),
                ..DeleteTaskRequest::default()
            },
        ));
        assert_eq!(refused, Err(CONVERSATION_BUSY.to_string()));
        assert!(Path::new(&workspace.root_path).exists());
        assert!(block_on(fixture.repo.get_workspace(&workspace.id))
            .unwrap()
            .is_some());
    }
}
