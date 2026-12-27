//! `GET /api/v1/task-list`: the tasks as this computer lists them, for
//! another DCC that lists this machine's tasks with its own
//! (`crate::task_list`).

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/task-list", get(task_list))
}

async fn task_list(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    State(backend): State<Arc<HttpBackend>>,
) -> Result<Json<crate::task_list::TaskList>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let mut read = tokio::task::spawn_blocking(move || crate::task_list::read(&db_path))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::internal)?;
    if let Some(care) = &mut read.care {
        care.works_alone = backend.unattended.get().is_some();
    }
    Ok(Json(read))
}
