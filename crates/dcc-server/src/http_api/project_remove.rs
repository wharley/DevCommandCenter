//! `POST /api/v1/repositories/remove`: "Remover projeto" for another DCC
//! whose "Nova tarefa" lists this machine's projects, as the app's own does
//! it here (`dcc_infra::workspace_deletion::project`). With `check` nothing
//! changes: it answers the tasks that would go, or why it cannot be removed
//! now. The phone never reaches it (`remote_connector::path_allowed_for`).
use super::*;
use dcc_core::domain::repository::RepositoryId;
use dcc_infra::workspace_deletion::project;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/repositories/remove", post(remove))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoveInput {
    repository_id: String,
    #[serde(default)]
    check: bool,
}

async fn remove(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<RemoveInput>,
) -> Result<Json<Value>, HttpApiError> {
    // The text as it is: the asking app reads the refusal out of it.
    let refused = |message| HttpApiError::Refused("remove_refused", message, Value::Null);
    let id = RepositoryId(input.repository_id);
    if input.check {
        let tasks = project::project_tasks(&backend.workspace, &id)
            .await
            .map_err(refused)?;
        return Ok(Json(json!({ "taskIds": tasks })));
    }
    project::remove_project(&backend.workspace, &id)
        .await
        .map_err(refused)?;
    // The files its tasks' messages brought go with them, off the answer's way.
    let db_path = backend.workspace.db_path.clone();
    tokio::task::spawn_blocking(move || super::uploads::sweep(db_path));
    Ok(Json(json!({ "removed": true })))
}
