//! Conversations without a project (`dcc_core::domain::no_project`). Each is
//! a task in a folder of its own; from there on it is sent to, listed,
//! completed and deleted by the tasks' own routes.
//!
//! - `POST /api/v1/conversations`: starts one. `{ name, request? }`.
//! - `POST /api/v1/conversations/:id/folder`: names the folder after the
//!   first request, before its session starts.
//! - `GET /api/v1/conversations/:id/folder`: where it is and how many files
//!   it has, for the dialog that deletes it, and the project its session
//!   starts with; and whether to offer to make it a project.
//! - `POST /api/v1/conversations/:id/offer`: that offer was answered.
//! - `POST /api/v1/conversations/:id/project`: it becomes a project.
//!   `{ name }`; 409 `conversation_busy` while an agent works in it.
//! - `POST /api/v1/machines/:id/conversations`: starts one on a machine.
//!
//! The phone starts one as it does a task (`POST /api/v1/mobile/tasks`, with
//! `conversation`), and reads and answers the rest under
//! `/api/v1/mobile/workspaces/:id/conversation`, which goes to the machine
//! that has it like everything else of a task (`machine_forward`).
use super::*;
use dcc_core::application::{CreateWorkspaceForRepoInput, WorkspaceIsolationMode};
use dcc_core::domain::no_project::{conversation_project_id, is_conversation, words_of_folder};
use dcc_core::domain::repository::repository_display_name;
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::conversation_code::has_code;
use dcc_infra::conversation_folder;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::workspace_deletion::conversation::CONVERSATION_BUSY;
use std::path::Path as FsPath;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/conversations", post(create))
        .route(
            "/api/v1/conversations/:id/folder",
            get(folder).post(name_folder),
        )
        .route("/api/v1/conversations/:id/offer", post(answer_offer))
        .route("/api/v1/conversations/:id/project", post(make_project))
        .route("/api/v1/machines/:id/conversations", post(create_there))
        .route("/api/v1/mobile/workspaces/:id/conversation", get(folder))
        .route(
            "/api/v1/mobile/workspaces/:id/conversation/offer",
            post(answer_offer),
        )
        .route(
            "/api/v1/mobile/workspaces/:id/conversation/project",
            post(make_project),
        )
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

/// The one a phone asked for, named after its request from the start.
pub(super) async fn start_for_phone(
    backend: &HttpBackend,
    repo: &SqliteWorkspaceRepo,
    title: &str,
    request: &str,
) -> Result<dcc_core::domain::workspace::Workspace, HttpApiError> {
    screen_only::guard(backend)?;
    let app = desktop_app(backend)?;
    let home = conversation_folder::home().map_err(HttpApiError::internal)?;
    let input = CreateInput {
        name: title.to_string(),
        request: request.to_string(),
    };
    let made = create_in(&backend.workspace.db_path, &app, &home, input)
        .await
        .map_err(HttpApiError::bad_request)?;
    let id = made["workspaceId"].as_str().unwrap_or_default();
    repo.get_workspace(&WorkspaceId(id.to_string()))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .ok_or_else(|| HttpApiError::internal("the conversation was not kept"))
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
    let repo = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let workspace = repo
        .get_workspace(&WorkspaceId(id))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .filter(|workspace| is_conversation(&workspace.project_id.0))
        .ok_or_else(|| HttpApiError::not_found("conversation not found"))?;
    let root = PathBuf::from(workspace.root_path.trim());
    let answered = repo
        .project_offer_answered(&workspace.id)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let (files, offer) = {
        let root = root.clone();
        tokio::task::spawn_blocking(move || {
            let files = conversation_folder::count_files(&root);
            (files, !answered && files > 0 && has_code(&root))
        })
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
    };
    let suggested = root
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(words_of_folder);
    Ok(Json(json!({
        "rootPath": root,
        "suggestedName": suggested,
        "projectId": workspace.project_id,
        "files": files,
        "offerProject": offer,
    })))
}

async fn answer_offer(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .and_then(|repo| repo.answer_project_offer(&WorkspaceId(id)))
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({ "answered": true })))
}

#[derive(Debug, Deserialize)]
struct ProjectInput {
    name: String,
}

async fn make_project(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
    Json(input): Json<ProjectInput>,
) -> Result<Json<Value>, HttpApiError> {
    let home = conversation_folder::home().map_err(HttpApiError::internal)?;
    let project = backend
        .sessions
        .make_conversation_a_project(&home, &WorkspaceId(id), &input.name)
        .await
        .map_err(|error| {
            let message = error.to_string();
            if message.contains(CONVERSATION_BUSY) {
                HttpApiError::Refused(CONVERSATION_BUSY, message, Value::Null)
            } else {
                HttpApiError::bad_request(message)
            }
        })?;
    Ok(Json(json!({
        "projectId": project.project_id,
        "repositoryId": project.id,
        "name": repository_display_name(&project),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::session::{Session, SessionEventKind, SessionState};
    use dcc_core::domain::thread::{Thread, ThreadId};
    use dcc_core::ports::{RepositoryRepo, SessionEventRepo, SessionRepo, ThreadRepo};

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
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn it_becomes_a_project_in_the_folder_it_has() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().canonicalize().unwrap();
        let db = data.join("dcc.sqlite");
        let app = dcc_tauri::app_events::AppEvents::silent();
        let input = CreateInput {
            name: "Nova conversa".into(),
            request: "Planilha de clientes".into(),
        };
        let made = create_in(&db, &app, home.path(), input).await.unwrap();
        let id = WorkspaceId(made["workspaceId"].as_str().unwrap().into());
        let repo = SqliteWorkspaceRepo::open(&db).unwrap();
        let before = repo.get_workspace(&id).await.unwrap().unwrap();

        let state = SessionCommandState::new_headless(db.clone(), data.join("app"));
        let session = Session {
            id: SessionId("s-1".into()),
            project_id: before.project_id.clone(),
            workspace_id: id.clone(),
            additional_workspace_ids: Vec::new(),
            provider_id: "codex".into(),
            model: None,
            provider_runtime: None,
            working_directory_override: None,
            state: SessionState::Active,
            created_at: "2027-01-01T00:00:00Z".into(),
            updated_at: "2027-01-01T00:00:00Z".into(),
        };
        SessionRepo::save_session(&state, &session).await.unwrap();
        let thread = Thread {
            id: ThreadId("t-1".into()),
            project_id: before.project_id.clone(),
            session_id: Some(session.id.clone()),
            title: "Clientes".into(),
            archived_at: None,
        };
        ThreadRepo::save_thread(&state, &thread).await.unwrap();
        repo.answer_project_offer(&id).unwrap();
        assert!(repo.project_offer_answered(&id).unwrap());

        let become_one = |name: &'static str| {
            let (state, id, home) = (&state, &id, home.path());
            async move { state.make_conversation_a_project(home, id, name).await }
        };
        assert!(become_one("  ").await.is_err(), "it needs a name");
        let project = become_one("Controle de  clientes").await.unwrap();
        assert_eq!(repository_display_name(&project), "Controle de clientes");
        assert!(!is_conversation(&project.project_id.0));
        assert!(project.project_id.0.contains("planilha-clientes"));

        // The same task and folder, every record of the new project.
        let after = repo.get_workspace(&id).await.unwrap().unwrap();
        assert_eq!(after.root_path, before.root_path);
        assert_eq!(after.project_id, project.project_id);
        let kept = state.peek_session(&session.id).await.unwrap().unwrap();
        assert_eq!(kept.project_id, project.project_id);
        let said = SessionEventRepo::list_events_by_session(&state, &session.id)
            .await
            .unwrap();
        assert!(said.iter().any(|event| matches!(
            &event.kind,
            SessionEventKind::ConversationBecameProject { name } if name == "Controle de clientes"
        )));

        // What was being saved of the conversation does not undo it.
        SessionRepo::save_session(&state, &session).await.unwrap();
        ThreadRepo::save_thread(&state, &thread).await.unwrap();
        repo.save_workspace(&before).await.unwrap();
        let kept = state.peek_session(&session.id).await.unwrap().unwrap();
        assert_eq!(kept.project_id, project.project_id);
        let kept = repo.get_workspace(&id).await.unwrap().unwrap();
        assert_eq!(kept.project_id, project.project_id);

        // Asked again: the same project, its name as it is.
        let again = become_one("Outro").await.unwrap();
        assert_eq!(again.project_id, project.project_id);
        assert_eq!(repository_display_name(&again), "Controle de clientes");
        assert_eq!(repo.list_repositories().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_projects_task_does_not_become_one_again() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().canonicalize().unwrap();
        let db = data.join("dcc.sqlite");
        let state = SessionCommandState::new_headless(db, data.join("app"));
        let gone = WorkspaceId("gone".into());
        assert!(state
            .make_conversation_a_project(home.path(), &gone, "x")
            .await
            .is_err());
    }
}
