use std::collections::HashMap;

use dcc_core::domain::project::ProjectId;
use dcc_core::domain::workspace::{Workspace, WorkspaceId, WorkspaceState};
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_server::task_list::TaskList;
use futures::executor::block_on;

use super::load;
use crate::data::machine_lists::{MachineTasks, Reach, set_for_tests};
use crate::data::task_place::TaskPlace;

fn task(id: &str, root: &str, updated: &str) -> Workspace {
    Workspace {
        id: WorkspaceId(id.into()),
        project_id: ProjectId("p-1".into()),
        name: Some(id.into()),
        root_path: root.into(),
        base_branch: "main".into(),
        worktree_path: None,
        source: None,
        state: WorkspaceState::Ready,
        setup_report: None,
        pinned_at: None,
        snoozed_until: None,
        reopened_at: None,
        created_at: updated.into(),
        updated_at: updated.into(),
    }
}

#[test]
fn the_list_joins_this_macs_tasks_with_each_machines_own() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("database.sqlite");
    // The app's tables, as the running app has them.
    dcc_infra::db::SqliteSessionRepo::open(&db).unwrap();
    let workspaces = SqliteWorkspaceRepo::open(&db).unwrap();
    block_on(workspaces.save_workspace(&task("local", "/Users/me/repo", "2026-12-17T01:00:00Z")))
        .unwrap();
    set_for_tests(vec![MachineTasks {
        machine: "m-1".into(),
        name: "VPS".into(),
        reach: Reach::Online,
        read_at: None,
        list: TaskList {
            workspaces: vec![
                task("on-vps", "/home/dcc/repo", "2026-12-17T02:00:00Z"),
                task("from-phone", "/home/dcc/repo", "2026-12-16T00:00:00Z"),
            ],
            sessions: HashMap::new(),
            ..TaskList::default()
        },
    }]);
    let data = load(&db, "Nova tarefa").unwrap();
    set_for_tests(Vec::new());

    let listed: Vec<(&str, &str)> = data
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task.root_path.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("on-vps", "dcc-machine://m-1/home/dcc/repo"),
            ("local", "/Users/me/repo"),
            ("from-phone", "dcc-machine://m-1/home/dcc/repo"),
        ]
    );
    assert_eq!(
        TaskPlace::machine_of_task("from-phone").as_deref(),
        Some("m-1")
    );
    assert_eq!(TaskPlace::machine_of_task("local"), None);
}

/// A conversation without a project is on the list; the project it has
/// inside is offered nowhere.
#[test]
fn a_conversations_hidden_project_is_no_project_of_the_list() {
    use dcc_core::domain::no_project::conversation_project_id;
    use dcc_core::domain::repository::{Repository, RepositoryId};
    use dcc_core::ports::RepositoryRepo;

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("database.sqlite");
    dcc_infra::db::SqliteSessionRepo::open(&db).unwrap();
    let repo = SqliteWorkspaceRepo::open(&db).unwrap();
    let at = "2027-01-01T00:00:00Z";
    for (id, project, root) in [
        ("loja", "loja".to_string(), "/code/loja"),
        ("conversa", conversation_project_id("1"), "/h/.dcc/conversas/x"),
    ] {
        let mut workspace = task(id, root, at);
        workspace.project_id = ProjectId(project.clone());
        block_on(repo.save_workspace(&workspace)).unwrap();
        block_on(repo.save_repository(&Repository {
            id: RepositoryId(root.into()),
            project_id: ProjectId(project),
            name: id.into(),
            display_name: None,
            icon: None,
            color: None,
            logo: None,
            pinned_at: None,
            root_path: root.into(),
            base_branch: "main".into(),
            remote: None,
            remote_url: None,
            forge_provider: None,
            forge_login: None,
            created_at: at.into(),
            updated_at: at.into(),
        }))
        .unwrap();
    }
    let data = load(&db, "Nova tarefa").unwrap();
    let projects: Vec<&str> = data.projects.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(projects, ["loja"]);
    let talk = data.tasks.iter().find(|task| task.id == "conversa").unwrap();
    assert!(talk.is_conversation());
}
