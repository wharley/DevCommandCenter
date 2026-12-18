//! The language servers of this machine's tasks, for a paired desktop's
//! editor (`lsp_host`): start one in a task's checkout, write to it, stop it,
//! read the checkout's files as the agent left them, and "Ativar" a language
//! here. What the servers say goes out on `/api/v1/lsp/events/stream`.

use super::git_changes::task_checkout;
use super::*;
use crate::lsp_host;
use dcc_infra::lsp::Language;

/// Bigger files are not sent (the editor's limit).
const MAX_TEXT: usize = 250_000;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/lsp/spawn", post(spawn))
        .route("/api/v1/lsp/read", post(read))
        .route("/api/v1/lsp/install", post(install))
        .route("/api/v1/lsp/:id/write", post(write))
        .route("/api/v1/lsp/:id/kill", post(kill))
        .route("/api/v1/lsp/diagnostics/:ask", post(diagnostics_answer))
}

fn language(key: &str) -> Result<Language, HttpApiError> {
    Language::from_key(key).ok_or_else(|| HttpApiError::bad_request("unknown language"))
}

fn blocking_failed(error: tokio::task::JoinError) -> HttpApiError {
    HttpApiError::internal(error.to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpawnBody {
    workspace_root: String,
    language: String,
    client: String,
}

/// `{id, name}`, or `{missing: true}` when this machine has no server for it.
async fn spawn(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<SpawnBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let language = language(&body.language)?;
    if body.client.trim().is_empty() {
        return Err(HttpApiError::bad_request("client is required"));
    }
    let (client, root) = (body.client, body.workspace_root);
    let started = tokio::task::spawn_blocking(move || lsp_host::spawn(&client, language, &root))
        .await
        .map_err(blocking_failed)?
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(match started {
        Some((id, name)) => json!({ "id": id, "name": name }),
        None => json!({ "missing": true }),
    }))
}

#[derive(Debug, Deserialize)]
struct WriteBody {
    client: String,
    data: String,
}

async fn write(
    Path(id): Path<String>,
    Json(body): Json<WriteBody>,
) -> Result<Json<Value>, HttpApiError> {
    tokio::task::spawn_blocking(move || lsp_host::write(&id, &body.client, &body.data))
        .await
        .map_err(blocking_failed)?
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct KillBody {
    client: String,
}

async fn kill(
    Path(id): Path<String>,
    Json(body): Json<KillBody>,
) -> Result<Json<Value>, HttpApiError> {
    let killed = tokio::task::spawn_blocking(move || lsp_host::kill(&id, &body.client))
        .await
        .map_err(blocking_failed)?;
    Ok(Json(json!({ "ok": killed })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadBody {
    workspace_root: String,
    paths: Vec<String>,
}

/// `{files: {path: text}}`: the files as they are on this machine's disk;
/// one missing, unreadable or too big is left out.
async fn read(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<ReadBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let (root, paths) = (body.workspace_root, body.paths);
    let files = tokio::task::spawn_blocking(move || {
        use dcc_infra::workspace_file_preview::{
            read_worktree_file_text, validate_git_relative_path,
        };
        let mut files = serde_json::Map::new();
        for path in paths {
            let Ok(relative) = validate_git_relative_path(&path) else {
                continue;
            };
            if let Ok(Some(text)) = read_worktree_file_text(&root, &relative) {
                if text.len() <= MAX_TEXT {
                    files.insert(path, Value::String(text));
                }
            }
        }
        files
    })
    .await
    .map_err(blocking_failed)?;
    Ok(Json(json!({ "files": files })))
}

#[derive(Debug, Deserialize)]
struct InstallBody {
    language: String,
}

/// "Ativar" on this machine: `{version}`.
async fn install(Json(body): Json<InstallBody>) -> Result<Json<Value>, HttpApiError> {
    let language = language(&body.language)?;
    let version = tokio::task::spawn_blocking(move || dcc_infra::lsp::install(language))
        .await
        .map_err(blocking_failed)?
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "version": version })))
}

#[derive(Debug, Deserialize)]
struct AnswerBody {
    client: String,
    #[serde(default)]
    report: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

/// The desktop editor's answer to an agent's `dcc_diagnostics` here.
async fn diagnostics_answer(
    Path(ask): Path<u64>,
    Json(body): Json<AnswerBody>,
) -> Result<Json<Value>, HttpApiError> {
    let answer = match (body.report, body.error) {
        (Some(report), _) => Ok(report),
        (None, Some(error)) => Err(error),
        (None, None) => return Err(HttpApiError::bad_request("report or error is required")),
    };
    Ok(Json(
        json!({ "ok": lsp_host::answered(ask, &body.client, answer) }),
    ))
}
