//! `POST /api/v1/workspaces/:id/delete`: deletes a task here as the app's
//! own "Excluir" does (`dcc_infra::workspace_deletion`), for another DCC
//! whose list shows this task: deleting it there deletes it here. The
//! phone never reaches it (`remote_connector::path_allowed_for`).
use super::*;
use dcc_infra::workspace_deletion::{self as deletion, DeleteTaskRequest};

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/workspaces/:id/delete", post(delete))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DeleteInput {
    /// The person saw the child tasks' edits that would be lost and said yes.
    discard_delegation_changes: bool,
}

async fn delete(
    State(backend): State<Arc<HttpBackend>>,
    Path(workspace_id): Path<String>,
    body: Option<Json<DeleteInput>>,
) -> Result<Json<Value>, HttpApiError> {
    let input = body.map(|Json(input)| input).unwrap_or_default();
    deletion::delete_workspace(
        &backend.workspace,
        DeleteTaskRequest {
            workspace_id,
            delete_remote_branch: false,
            expected_remote_target: None,
            discard_delegation_changes: input.discard_delegation_changes,
        },
    )
    .await
    // The text as it is: the asking app reads the refusals out of it
    // (the child tasks' edits, the undo still open).
    .map_err(|message| HttpApiError::Refused("delete_refused", message, Value::Null))?;
    Ok(Json(json!({ "deleted": true })))
}
