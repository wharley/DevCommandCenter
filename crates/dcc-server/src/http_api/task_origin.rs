//! `GET /api/v1/tasks/:id/origin`: where a task came from, for another DCC
//! whose task lives here (`crate::task_origin`).

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/tasks/:id/origin", get(origin))
}

async fn origin(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Path(task): Path<String>,
) -> Result<Json<crate::task_origin::TaskCameFrom>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let read = tokio::task::spawn_blocking(move || crate::task_origin::read(&db_path, &task))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::internal)?;
    Ok(Json(read))
}
