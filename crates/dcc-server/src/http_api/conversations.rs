//! Conversations without a project (`dcc_core::domain::no_project`). Each is
//! a task in a folder of its own; from there on it is sent to, listed,
//! completed and deleted by the tasks' own routes.
//!
//! - `POST /api/v1/conversations`: starts one. `{ name, request? }`.
//! - `POST /api/v1/conversations/:id/folder`: names the folder after the
//!   first request, before its session starts.
//! - `GET /api/v1/conversations/:id/folder`: where it is and how many files
//!   it has, for the dialog that deletes it, and the project its session
//!   starts with.
//! - `POST /api/v1/machines/:id/conversations`: starts one on a machine.
use super::*;
use dcc_core::application::{CreateWorkspaceForRepoInput, WorkspaceIsolationMode};
use dcc_core::domain::no_project::{conversation_project_id, is_conversation};
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::conversation_folder;
use dcc_infra::db::SqliteWorkspaceRepo;
use std::path::Path as FsPath;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/conversations", post(create))
        .route(
            "/api/v1/conversations/:id/folder",
            get(folder).post(name_folder),
        )
        .route("/api/v1/machines/:id/conversations", post(create_there))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateInput {
    /// What the list shows until the first request names it.
    name: String,
    /// What is going to be asked, when it is known already.
    #[serde(default)]
    request: String,
}

async fn create(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<CreateInput>,
) -> Result<Json<Value>, HttpApiError> {
    screen_only::guard(&backend)?;
    let app = desktop_app(&backend)?;
    let home = conversation_folder::home().map_err(HttpApiError::internal)?;
    create_in(&backend.workspace.db_path, &app, &home, input)
        .await
        .map(Json)
        .map_err(HttpApiError::bad_request)
}

async fn create_in(
    db_path: &FsPath,
    app: &dcc_tauri::app_events::AppEvents,
    home: &FsPath,
    input: CreateInput,
) -> Result<Value, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let root = {
        let (home, id) = (home.to_path_buf(), id.clone());
        tokio::task::spawn_blocking(move || conversation_folder::create(&home, &id, &input.request))
            .await
            .map_err(|error| error.to_string())??
    };
    let repo = SqliteWorkspaceRepo::open(db_path).map_err(|error| error.to_string())?;
    let created = dcc_tauri::commands::workspace_commands::create_workspace_for_repo_with_repo(
        &repo,
        app,
        CreateWorkspaceForRepoInput {
            project_id: dcc_core::domain::project::ProjectId(conversation_project_id(&id)),
            workspace_root: root.to_string_lossy().into_owned(),
            base_branch: "main".into(),
            name: Some(input.name),
            isolation_mode: Some(WorkspaceIsolationMode::LocalDirect),
            context_folders: Vec::new(),
        },
    )
    .await;
    match created {
        Ok(output) => Ok(json!({
            "workspaceId": output.workspace.id,
            "setupReport": output.setup_report,
            "setupHints": output.setup_hints,
        })),
        Err(error) => {
            // No conversation has it: an empty folder stays for no one.
            conversation_folder::remove_if_empty(home, &root);
            Err(error)
        }
    }
}

async fn create_there(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(machine_id): Path<String>,
    Json(input): Json<Value>,
) -> Result<Json<Value>, HttpApiError> {
    machine_tasks::operator(&device)?;
    let answer = machine_tasks::machine_json(
        &backend,
        &machine_id,
        "POST",
        "/api/v1/conversations",
        Some(&input),
    )
    .await
    .map_err(HttpApiError::BadGateway)?;
    machine_tasks::created_there(&backend, machine_id, answer).await
}

#[derive(Debug, Deserialize)]
struct NameInput {
    request: String,
}

async fn name_folder(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
    Json(input): Json<NameInput>,
) -> Result<Json<Value>, HttpApiError> {
    let repo = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let home = conversation_folder::home().map_err(HttpApiError::internal)?;
    let root = conversation_folder::name_after(&repo, &home, &id, &input.request)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "rootPath": root })))
}

async fn folder(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    let workspace = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .get_workspace(&WorkspaceId(id))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .filter(|workspace| is_conversation(&workspace.project_id.0))
        .ok_or_else(|| HttpApiError::not_found("conversation not found"))?;
    let root = PathBuf::from(workspace.root_path.trim());
    let files = {
        let root = root.clone();
        tokio::task::spawn_blocking(move || conversation_folder::count_files(&root))
            .await
            .map_err(|error| HttpApiError::internal(error.to_string()))?
    };
    Ok(Json(json!({
        "rootPath": root,
        "projectId": workspace.project_id,
        "files": files,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::ports::RepositoryRepo;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_conversation_is_a_task_in_a_folder_of_its_own() {
        let home = tempfile::tempdir().unwrap();
        let db = home.path().join("dcc.sqlite");
        let app = dcc_tauri::app_events::AppEvents::silent();
        let start = |request: &str| {
            create_in(
                &db,
                &app,
                home.path(),
                CreateInput {
                    name: "Nova conversa".into(),
                    request: request.into(),
                },
            )
        };
        let first = start("").await.unwrap();
        let second = start("Comparar planos").await.unwrap();
        assert_ne!(first["workspaceId"], second["workspaceId"]);

        let repo = SqliteWorkspaceRepo::open(&db).unwrap();
        let tasks = repo.list_workspaces().await.unwrap();
        assert_eq!(tasks.len(), 2);
        for task in &tasks {
            assert!(is_conversation(&task.project_id.0));
            assert_eq!(task.name.as_deref(), Some("Nova conversa"));
            assert_eq!(task.worktree_path, None);
            assert!(FsPath::new(&task.root_path).join(".git").exists());
        }
        assert_ne!(tasks[0].root_path, tasks[1].root_path);
        assert_ne!(tasks[0].project_id, tasks[1].project_id);
        assert_eq!(repo.list_repositories().await.unwrap().len(), 2);
    }
}
