//! A task's checkout as the code column shows it, for a paired desktop
//! whose task runs on this machine: its status, its files, the branch
//! against its base, a change's two versions, and the task with its pull
//! request. The same readers the app uses on its own disk
//! (`dcc_infra::task_checkout`, `workspace_git`), so "Arquivos", "Mudanças"
//! and the delivery are the same for a task of either computer.

use super::git_changes::task_checkout;
use super::*;
use base64::Engine;
use dcc_core::domain::workspace_git::WorkspaceGitPreviewScope;
use dcc_infra::{task_checkout as checkout, workspace_file_preview, workspace_git};

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/git/checkout/status", post(status))
        .route("/api/v1/git/checkout/files", post(files))
        .route("/api/v1/git/checkout/branch-diff", post(branch_diff))
        .route("/api/v1/git/checkout/preview", post(preview))
        .route("/api/v1/git/checkout/delivery", post(delivery))
        .route("/api/v1/git/checkout/projects", post(projects))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckoutBody {
    workspace_root: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeliveryBody {
    workspace_root: String,
    #[serde(default)]
    branch: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewBody {
    workspace_root: String,
    path: String,
    status: String,
    scope: WorkspaceGitPreviewScope,
    #[serde(default)]
    base: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectsBody {
    workspace_id: String,
}

/// Runs a read of the checkout off the runtime and answers it as JSON.
async fn read<T, F>(
    backend: &HttpBackend,
    root: String,
    job: F,
) -> Result<Json<Value>, HttpApiError>
where
    T: serde::Serialize + Send + 'static,
    F: FnOnce(&str) -> Result<T, String> + Send + 'static,
{
    task_checkout(backend, &root).await?;
    let answer = tokio::task::spawn_blocking(move || job(&root))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!(answer)))
}

async fn status(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<CheckoutBody>,
) -> Result<Json<Value>, HttpApiError> {
    read(
        &backend,
        body.workspace_root,
        workspace_git::read_workspace_git_status,
    )
    .await
}

async fn files(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<CheckoutBody>,
) -> Result<Json<Value>, HttpApiError> {
    read(&backend, body.workspace_root, checkout::files).await
}

async fn branch_diff(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<CheckoutBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let diff =
        workspace_git::workspace_git_branch_diff(&backend.workspace.db_path, &body.workspace_root)
            .await
            .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!(diff)))
}

/// The file's two versions as bytes (base64): an image or a PDF is drawn
/// there as a local one is.
async fn preview(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<PreviewBody>,
) -> Result<Json<Value>, HttpApiError> {
    read(&backend, body.workspace_root, move |root| {
        // The path is checked there: relative, inside the checkout.
        let (original, modified, inline) = workspace_file_preview::file_preview_bytes(
            root,
            &body.path,
            &body.status,
            &body.scope,
            body.base.as_deref(),
        )?;
        let encoded = |bytes: Vec<u8>| base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(json!({
            "original": encoded(original),
            "modified": encoded(modified),
            "inline": inline,
        }))
    })
    .await
}

async fn delivery(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<DeliveryBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let read = checkout::delivery(
        &backend.workspace.db_path,
        &body.workspace_root,
        body.branch,
    )
    .await;
    Ok(Json(json!(read)))
}

/// The projects of a task with more than one, each `[task id, name]`.
async fn projects(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<ProjectsBody>,
) -> Json<Value> {
    Json(json!(
        checkout::projects(&backend.workspace.db_path, &body.workspace_id).await
    ))
}
