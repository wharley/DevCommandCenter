use std::future::Future;
use std::path::PathBuf;
use std::sync::Mutex;

use dcc_core::domain::project::ProjectId;
use dcc_core::domain::workspace::WorkspaceState;
use dcc_core::domain::workspace_bundle::{
    WorkspaceBundle, WorkspaceBundleId, WorkspaceBundleIsolation, WorkspaceBundleMember,
    WorkspaceBundleState,
};
use futures::executor::block_on;

use super::*;

/// A process with these tasks' agents at work, whose memory may be off.
pub(crate) struct Fake {
    db: PathBuf,
    running: Vec<String>,
    memory: Result<(), String>,
    saved: Mutex<Vec<String>>,
}

impl Fake {
    pub(crate) fn at(db: PathBuf, running: &[&str]) -> Self {
        Self {
            db,
            running: running.iter().map(|id| id.to_string()).collect(),
            memory: Ok(()),
            saved: Mutex::default(),
        }
    }
}

impl DeletionRuntime for Fake {
    fn db_path(&self) -> &Path {
        &self.db
    }

    fn app_data_dir(&self) -> &Path {
        self.db.parent().unwrap()
    }

    fn checkpoint_memory(
        &self,
        ids: &[WorkspaceId],
    ) -> impl Future<Output = Result<(), String>> + Send {
        self.saved
            .lock()
            .unwrap()
            .extend(ids.iter().map(|id| id.0.clone()));
        std::future::ready(self.memory.clone())
    }

    fn any_running(
        &self,
        ids: &[WorkspaceId],
    ) -> impl Future<Output = Result<bool, String>> + Send {
        std::future::ready(Ok(ids.iter().any(|id| self.running.contains(&id.0))))
    }

    fn git_mutation<T, F>(
        &self,
        root: &str,
        operation: F,
    ) -> impl Future<Output = Result<T, String>> + Send
    where
        T: Send + 'static,
        F: FnOnce(&Path) -> Result<T, String> + Send + 'static,
    {
        std::future::ready(operation(Path::new(root)))
    }

    fn git_mutation_for_workspace<T, F>(
        &self,
        _: &WorkspaceId,
        root: &str,
        operation: F,
    ) -> impl Future<Output = Result<T, String>> + Send
    where
        T: Send + 'static,
        F: FnOnce(&Path) -> Result<T, String> + Send + 'static,
    {
        std::future::ready(operation(Path::new(root)))
    }

    fn git_pair_mutation<T, F>(
        &self,
        root: &str,
        secondary: PathBuf,
        operation: F,
    ) -> impl Future<Output = Result<T, String>> + Send
    where
        T: Send + 'static,
        F: FnOnce(&Path, &Path) -> Result<T, String> + Send + 'static,
    {
        std::future::ready(operation(Path::new(root), &secondary))
    }

    fn clear_delivery_failures(&self, _: &str) {}
}

/// `loja` with two tasks of its own ("a", "b"); "b" also works in `api`,
/// whose own task is "c".
struct Fixture {
    dir: tempfile::TempDir,
    runtime: Fake,
    repo: SqliteWorkspaceRepo,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("dcc.sqlite");
        let repo = SqliteWorkspaceRepo::open(&db).unwrap();
        let fixture = Self {
            runtime: Fake::at(db, &[]),
            dir,
            repo,
        };
        for (id, project) in [("a", "loja"), ("b", "loja"), ("b-api", "api"), ("c", "api")] {
            fixture.task(id, project);
        }
        let bundle_id = WorkspaceBundleId("b".into());
        let member = |id: &str, position| WorkspaceBundleMember {
            bundle_id: bundle_id.clone(),
            workspace_id: WorkspaceId(id.into()),
            created_for_bundle: true,
            position,
        };
        block_on(fixture.repo.save_workspace_bundle(
            &WorkspaceBundle {
                id: bundle_id.clone(),
                name: "Frete grátis".into(),
                primary_workspace_id: WorkspaceId("b".into()),
                state: WorkspaceBundleState::Ready,
                isolation: WorkspaceBundleIsolation::default(),
                created_at: "2026-12-01T00:00:00Z".into(),
                updated_at: "2026-12-01T00:00:00Z".into(),
            },
            &[member("b", 0), member("b-api", 1)],
        ))
        .unwrap();
        fixture
    }

    fn root(&self, project: &str) -> String {
        self.dir.path().join(project).to_string_lossy().into_owned()
    }

    fn worktree(&self, id: &str) -> PathBuf {
        self.dir.path().join("worktrees").join(id)
    }

    fn task(&self, id: &str, project: &str) {
        std::fs::create_dir_all(self.root(project)).unwrap();
        std::fs::create_dir_all(self.worktree(id)).unwrap();
        block_on(self.repo.save_workspace(&Workspace {
            id: WorkspaceId(id.into()),
            project_id: ProjectId(project.into()),
            name: Some(id.into()),
            root_path: self.root(project),
            base_branch: "main".into(),
            worktree_path: Some(self.worktree(id).to_string_lossy().into_owned()),
            source: None,
            state: WorkspaceState::Ready,
            setup_report: None,
            pinned_at: None,
            snoozed_until: None,
            reopened_at: None,
            created_at: "2026-12-01T00:00:00Z".into(),
            updated_at: "2026-12-01T00:00:00Z".into(),
        }))
        .unwrap();
    }

    fn remove(&self, project: &str) -> Result<(), String> {
        block_on(remove_project(
            &self.runtime,
            &RepositoryId(self.root(project)),
        ))
    }

    /// The tasks left, each with its folder still there.
    fn left(&self) -> Vec<String> {
        let mut ids: Vec<String> = block_on(self.repo.list_workspaces())
            .unwrap()
            .into_iter()
            .map(|workspace| workspace.id.0)
            .collect();
        ids.sort();
        for id in &ids {
            assert!(self.worktree(id).exists(), "{id}'s folder");
        }
        ids
    }
}

const ALL: [&str; 4] = ["a", "b", "b-api", "c"];

#[test]
fn a_project_goes_with_its_tasks_and_what_they_made_elsewhere() {
    let fixture = Fixture::new();
    let id = RepositoryId(fixture.root("loja"));
    let mut going: Vec<String> = block_on(project_tasks(&fixture.runtime, &id))
        .unwrap()
        .into_iter()
        .map(|id| id.0)
        .collect();
    going.sort();
    assert_eq!(going, ["a", "b", "b-api"]);
    assert_eq!(fixture.left(), ALL, "asking changes nothing");

    fixture.remove("loja").unwrap();
    assert_eq!(fixture.left(), ["c"]);
    for id in going {
        assert!(!fixture.worktree(&id).exists(), "{id}");
    }
    assert!(block_on(fixture.repo.list_workspace_bundles())
        .unwrap()
        .is_empty());
    // The person's own folder stays; the conversations were saved first.
    assert!(Path::new(&fixture.root("loja")).exists());
    let saved: BTreeSet<String> = fixture
        .runtime
        .saved
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    assert_eq!(saved.len(), 3);
    // Removed by another window meanwhile.
    fixture.remove("loja").unwrap();
}

#[test]
fn another_projects_task_keeps_the_project() {
    let fixture = Fixture::new();
    let refusal = fixture.remove("api").unwrap_err();
    assert_eq!(refusal, r#"project_in_other_tasks: ["Frete grátis"]"#);
    assert_eq!(fixture.left(), ALL);
}

#[test]
fn an_agent_at_work_keeps_the_project() {
    let mut fixture = Fixture::new();
    // Even in the task's other project.
    fixture.runtime.running = vec!["b-api".into()];
    assert_eq!(fixture.remove("loja").unwrap_err(), PROJECT_BUSY);
    fixture.runtime.running = vec!["c".into()];
    assert!(fixture.remove("loja").is_ok(), "another project's agent");
}

#[test]
fn conversations_not_saved_yet_keep_the_project() {
    let mut fixture = Fixture::new();
    fixture.runtime.memory = Err("offline".into());
    let refusal = fixture.remove("loja").unwrap_err();
    assert!(
        refusal.starts_with("memory export must finish"),
        "{refusal}"
    );
    assert_eq!(fixture.left(), ALL);
}
