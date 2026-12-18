//! `POST /api/v1/workspaces/:id/action`: the task list's change to a task
//! here (`crate::task_actions`), for another DCC whose list shows it. A
//! completion sends the task's conversations to the memory here, where
//! they are, as the app's own completion does.

use super::*;
use crate::task_actions::TaskAction;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/workspaces/:id/action", post(action))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionInput {
    action: TaskAction,
    bundle_id: Option<String>,
}

async fn action(
    State(backend): State<Arc<HttpBackend>>,
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Path(task): Path<String>,
    Json(input): Json<ActionInput>,
) -> Result<Json<Value>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let completed = tokio::task::spawn_blocking(move || {
        crate::task_actions::run(&db_path, &task, input.bundle_id.as_deref(), &input.action)
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(HttpApiError::bad_request)?;
    if !completed.is_empty() {
        let workspace = backend.workspace.clone();
        tokio::spawn(async move {
            if let Err(error) = workspace
                .checkpoint_ai_memory_for_workspaces(&completed, false)
                .await
            {
                eprintln!("[dcc] completion memory checkpoint failed: {error}");
            }
        });
    }
    Ok(Json(json!({ "ok": true })))
}
