//! Deleting a task here as the app's own "Excluir" does
//! (`dcc_infra::workspace_deletion`), for another DCC whose list shows this
//! task: deleting it there deletes it here. The phone never reaches these
//! (`remote_connector::path_allowed_for`).
//!
//! - `POST /api/v1/workspaces/delete-targets`: the remote branches the
//!   dialog offers to remove too.
//! - `POST /api/v1/workspaces/cleanup-scan`: what the tasks' worktrees and
//!   files take on this disk, and what deleting them would lose.
//! - `POST /api/v1/workspaces/:id/delete`: the deletion.
use super::*;
use dcc_infra::workspace_cleanup::{self, WorkspaceCleanupScanOutput};
use dcc_infra::workspace_deletion::{
    self as deletion, DeleteBundleRequest, DeleteTaskRequest, WorkspaceRemoteBranchDeletionTarget,
};

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/workspaces/:id/delete", post(delete))
        .route("/api/v1/workspaces/delete-targets", post(targets))
        .route("/api/v1/workspaces/cleanup-scan", post(scan))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DeleteInput {
    /// A multi-project task: all its worktrees go.
    bundle_id: Option<String>,
    /// The remote branches go too, as `delete-targets` offered them.
    delete_remote_branches: bool,
    expected_remote_targets: Vec<WorkspaceRemoteBranchDeletionTarget>,
    /// The person saw the child tasks' edits that would be lost and said yes.
    discard_delegation_changes: bool,
    /// A conversation without a project: the files it made go too.
    delete_files: bool,
}

async fn delete(
    State(backend): State<Arc<HttpBackend>>,
    Path(workspace_id): Path<String>,
    body: Option<Json<DeleteInput>>,
) -> Result<Json<Value>, HttpApiError> {
    let input = body.map(|Json(input)| input).unwrap_or_default();
    match input.bundle_id {
        Some(bundle_id) => {
            deletion::delete_workspace_bundle(
                &backend.workspace,
                DeleteBundleRequest {
                    bundle_id,
                    delete_remote_branches: input.delete_remote_branches,
                    expected_remote_targets: input.expected_remote_targets,
                },
            )
            .await
        }
        None => {
            deletion::delete_workspace(
                &backend.workspace,
                DeleteTaskRequest {
                    workspace_id,
                    delete_remote_branch: input.delete_remote_branches,
                    expected_remote_target: input.expected_remote_targets.into_iter().next(),
                    discard_delegation_changes: input.discard_delegation_changes,
                    delete_files: input.delete_files,
                },
            )
            .await
        }
    }
    // The text as it is: the asking app reads the refusals out of it
    // (the child tasks' edits, the undo still open).
    .map_err(|message| HttpApiError::Refused("delete_refused", message, Value::Null))?;
    // The files its messages brought go with it, off the answer's way.
    let db_path = backend.workspace.db_path.clone();
    tokio::task::spawn_blocking(move || super::uploads::sweep(db_path));
    Ok(Json(json!({ "deleted": true })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TargetsInput {
    workspace_id: String,
    bundle_id: Option<String>,
}

async fn targets(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<TargetsInput>,
) -> Json<Vec<WorkspaceRemoteBranchDeletionTarget>> {
    Json(
        deletion::task_remote_targets(
            &backend.workspace.db_path,
            &input.workspace_id,
            input.bundle_id.as_deref(),
        )
        .await,
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScanInput {
    workspace_ids: Vec<String>,
}

async fn scan(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<ScanInput>,
) -> Result<Json<WorkspaceCleanupScanOutput>, HttpApiError> {
    let targets =
        workspace_cleanup::cleanup_targets(&backend.workspace.db_path, input.workspace_ids)
            .await
            .map_err(HttpApiError::BadRequest)?;
    let db_path = backend.workspace.db_path.clone();
    let measure = move || {
        let mut scan = workspace_cleanup::measure_cleanup(targets)?;
        super::uploads::measure(&db_path, &mut scan);
        Ok(scan)
    };
    tokio::task::spawn_blocking(measure)
        .await
        .map_err(|error| HttpApiError::BadRequest(error.to_string()))?
        .map(Json)
        .map_err(HttpApiError::BadRequest)
}
