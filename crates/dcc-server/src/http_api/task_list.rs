//! `GET /api/v1/task-list`: the tasks as this computer lists them, for
//! another DCC that lists this machine's tasks with its own
//! (`crate::task_list`).

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/task-list", get(task_list))
}

async fn task_list(
    State(config): State<Arc<RwLock<HttpConfig>>>,
) -> Result<Json<crate::task_list::TaskList>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let read = tokio::task::spawn_blocking(move || crate::task_list::read(&db_path))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::internal)?;
    Ok(Json(read))
}
