//! The folder of a conversation without a project (`dcc_core::domain::
//! no_project`): one each, made when the conversation starts, named after
//! the request once there is one, and never removed with anything in it
//! unless the person says so.

use std::path::{Path, PathBuf};

use dcc_core::domain::no_project::{
    conversation_id, conversations_dir, folder_name, is_conversation_root,
};
use dcc_core::domain::workspace::WorkspaceId;
use dcc_core::ports::WorkspaceRepo;

use crate::db::SqliteWorkspaceRepo;
use crate::quiet_repo;

const INITIAL_COMMIT_MESSAGE: &str = "chore: conversation";
/// Past this the dialog says "mais de": no one counts a `node_modules`.
pub const MAX_COUNTED: usize = 9_999;

pub fn home() -> Result<PathBuf, String> {
    ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .ok_or_else(|| "could not find the home folder".to_string())
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Makes the folder of conversation `id`. When its repository cannot be
/// made nothing stays behind.
pub fn create(home: &Path, id: &str, request: &str) -> Result<PathBuf, String> {
    let parent = conversations_dir(home);
    std::fs::create_dir_all(&parent)
        .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    let root = parent.join(folder_name(&today(), request, id));
    // `create_dir`, not `_all`: a folder that is already there is another's.
    std::fs::create_dir(&root)
        .map_err(|error| format!("could not create {}: {error}", root.display()))?;
    only_mine(&root);
    if let Err(error) = quiet_repo::ensure(&root, INITIAL_COMMIT_MESSAGE) {
        remove_if_empty(home, &root);
        return Err(error);
    }
    Ok(root)
}

/// What is said here is the person's: no other user of the computer reads it.
fn only_mine(root: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = root;
}

/// Names the folder after the first request, before the agent starts in it:
/// from then on its conversation is bound to the path. With a session
/// already there, or nothing to name it after, it stays as it is. Answers
/// the folder it is in.
pub async fn name_after(
    repo: &SqliteWorkspaceRepo,
    home: &Path,
    workspace_id: &str,
    request: &str,
) -> Result<PathBuf, String> {
    let workspace = repo
        .get_workspace(&WorkspaceId(workspace_id.to_string()))
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("workspace not found: {workspace_id}"))?;
    let id = conversation_id(&workspace.project_id.0)
        .ok_or_else(|| "the task is of a project".to_string())?;
    let from = PathBuf::from(workspace.root_path.trim());
    if !is_conversation_root(home, &from) {
        return Ok(from);
    }
    // The day it started stays, whatever day the request comes.
    let day = from
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.get(..10))
        .map(str::to_string)
        .unwrap_or_else(today);
    let to = conversations_dir(home).join(folder_name(&day, request, id));
    if to == from || to.exists() {
        return Ok(from);
    }
    std::fs::rename(&from, &to).map_err(|error| error.to_string())?;
    match repo.move_conversation(&workspace.id, &from, &to) {
        Ok(true) => Ok(to),
        refused => {
            // Its records still say the old folder: back to it.
            std::fs::rename(&to, &from).map_err(|error| error.to_string())?;
            refused.map(|_| from).map_err(|error| error.to_string())
        }
    }
}

/// How many files the conversation made, up to [`MAX_COUNTED`] and one: the
/// folder's own repository and Finder's notes are not the person's.
pub fn count_files(root: &Path) -> usize {
    let mut count = 0;
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            // What cannot be read is never taken for empty.
            count += usize::from(folder.exists());
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name == ".DS_Store" || (folder == root && name == ".git") {
                continue;
            }
            // A link counts as itself: nothing outside is looked at.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(entry.path());
            } else {
                count += 1;
            }
            if count > MAX_COUNTED {
                return count;
            }
        }
    }
    count
}

/// Removes the folder when the conversation left no file in it.
pub fn remove_if_empty(home: &Path, root: &Path) {
    if count_files(root) == 0 {
        if let Err(error) = remove(home, root) {
            eprintln!("[DCC] conversation folder stays: {error}");
        }
    }
}

/// Removes the folder with everything in it: the person asked for it. Only
/// a conversation's own folder, and never through a link.
pub fn remove(home: &Path, root: &Path) -> Result<(), String> {
    if !is_conversation_root(home, root) {
        return Err(format!("{} is not a conversation's folder", root.display()));
    }
    match std::fs::symlink_metadata(root) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{}: {error}", root.display())),
        Ok(found) if !found.is_dir() => return Err(format!("{} is not a folder", root.display())),
        Ok(_) => {}
    }
    std::fs::remove_dir_all(root).map_err(|error| format!("{}: {error}", root.display()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::git_command::run_git_output;
    use dcc_core::domain::no_project::conversation_project_id;
    use dcc_core::domain::project::ProjectId;
    use dcc_core::domain::repository::{Repository, RepositoryId};
    use dcc_core::domain::session::{Session, SessionId, SessionState};
    use dcc_core::domain::workspace::{Workspace, WorkspaceState};
    use dcc_core::ports::{RepositoryRepo, SessionRepo};

    const AT: &str = "2027-01-01T00:00:00Z";

    #[test]
    fn a_folder_has_a_repository_of_its_own_even_inside_another() {
        let home = tempfile::tempdir().unwrap();
        // Someone who keeps the home folder in Git (dotfiles).
        quiet_repo::ensure(home.path(), "outer").unwrap();
        let root = create(home.path(), "c-1", "Comparar planos da VPS").unwrap();
        let top = run_git_output(&root.to_string_lossy(), &["rev-parse", "--show-toplevel"]);
        let top = String::from_utf8(top.unwrap().stdout).unwrap();
        assert_eq!(
            Path::new(top.trim()).canonicalize().unwrap(),
            root.canonicalize().unwrap()
        );
        assert!(root.to_string_lossy().ends_with("-comparar-planos-vps-c1"));
        // The same conversation twice never takes over the first's folder.
        assert!(create(home.path(), "c-1", "Comparar planos da VPS").is_err());
        assert!(root.join(".git").exists());
    }

    #[test]
    fn only_an_empty_folder_goes_by_itself() {
        let home = tempfile::tempdir().unwrap();
        let empty = create(home.path(), "a", "").unwrap();
        std::fs::write(empty.join(".DS_Store"), "x").unwrap();
        let used = create(home.path(), "b", "").unwrap();
        std::fs::create_dir(used.join("notas")).unwrap();
        std::fs::write(used.join("notas").join("a.md"), "x").unwrap();
        // Ignored by Git is still the person's file.
        std::fs::write(used.join(".gitignore"), "*.csv").unwrap();
        std::fs::write(used.join("b.csv"), "x").unwrap();
        assert_eq!(count_files(&empty), 0);
        assert_eq!(count_files(&used), 3);

        remove_if_empty(home.path(), &empty);
        remove_if_empty(home.path(), &used);
        assert!(!empty.exists());
        assert!(used.join("b.csv").exists());

        remove(home.path(), &used).unwrap();
        assert!(!used.exists());
        // Gone already is done.
        remove(home.path(), &used).unwrap();
    }

    #[test]
    fn nothing_but_a_conversations_folder_is_removed() {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join("projetos");
        std::fs::create_dir_all(&project).unwrap();
        assert!(remove(home.path(), &project).is_err());
        assert!(remove(home.path(), &conversations_dir(home.path())).is_err());
        #[cfg(unix)]
        {
            create(home.path(), "a", "").unwrap();
            let link = conversations_dir(home.path()).join("link");
            std::os::unix::fs::symlink(&project, &link).unwrap();
            assert!(remove(home.path(), &link).is_err());
        }
        assert!(project.exists());
    }

    pub(crate) fn stored(repo: &SqliteWorkspaceRepo, root: &Path, id: &str) -> WorkspaceId {
        let root_path = root.to_string_lossy().into_owned();
        let project_id = ProjectId(conversation_project_id(id));
        let workspace = Workspace {
            id: WorkspaceId(format!("w-{id}")),
            project_id: project_id.clone(),
            name: Some("Nova conversa".into()),
            root_path: root_path.clone(),
            base_branch: "main".into(),
            worktree_path: None,
            source: None,
            state: WorkspaceState::Ready,
            setup_report: None,
            pinned_at: None,
            snoozed_until: None,
            reopened_at: None,
            created_at: AT.into(),
            updated_at: AT.into(),
        };
        let repository = Repository {
            id: RepositoryId(root_path.clone()),
            project_id,
            name: "conversa".into(),
            display_name: None,
            icon: None,
            color: None,
            logo: None,
            pinned_at: None,
            root_path,
            base_branch: "main".into(),
            remote: None,
            remote_url: None,
            forge_provider: None,
            forge_login: None,
            created_at: AT.into(),
            updated_at: AT.into(),
        };
        futures::executor::block_on(async {
            repo.save_workspace(&workspace).await.unwrap();
            repo.save_repository(&repository).await.unwrap();
        });
        workspace.id
    }

    #[test]
    fn the_first_request_names_the_folder_and_its_records() {
        let home = tempfile::tempdir().unwrap();
        let db = home.path().join("dcc.sqlite");
        let sessions = crate::db::SqliteSessionRepo::open(&db).unwrap();
        let repo = SqliteWorkspaceRepo::open(&db).unwrap();
        let root = create(home.path(), "c-1", "").unwrap();
        let id = stored(&repo, &root, "c-1");
        let name = |request: &str| {
            futures::executor::block_on(name_after(&repo, home.path(), &id.0, request)).unwrap()
        };

        let named = name("Planilha de clientes da VPS");
        assert!(named
            .to_string_lossy()
            .ends_with("-planilha-clientes-vps-c1"));
        assert!(named.join(".git").exists() && !root.exists());
        let workspace = futures::executor::block_on(repo.get_workspace(&id))
            .unwrap()
            .unwrap();
        assert_eq!(Path::new(&workspace.root_path), named);
        let repositories = futures::executor::block_on(repo.list_repositories()).unwrap();
        assert_eq!(repositories.len(), 1);
        assert_eq!(repositories[0].id.0, repositories[0].root_path);
        assert_eq!(Path::new(&repositories[0].root_path), named);

        // With an agent in it the folder is where it is.
        futures::executor::block_on(SessionRepo::save_session(
            &sessions,
            &Session {
                id: SessionId("s-1".into()),
                project_id: ProjectId(conversation_project_id("c-1")),
                workspace_id: id.clone(),
                additional_workspace_ids: Vec::new(),
                provider_id: "codex".into(),
                model: None,
                provider_runtime: None,
                working_directory_override: None,
                state: SessionState::Active,
                created_at: AT.into(),
                updated_at: AT.into(),
            },
        ))
        .unwrap();
        assert_eq!(name("Outra coisa qualquer"), named);
        assert!(named.exists());
    }
}
