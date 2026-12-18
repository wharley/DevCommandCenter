//! `POST /api/v1/called-agents`: an agent of another DCC's team, as it is
//! set there now, just before it is bound to a conversation of a task here
//! (`dcc_infra::db`, `receive_called_agent`). A paired desktop's only.

use super::*;
use dcc_core::domain::called_agent::CalledAgent;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/called-agents", post(receive))
}

async fn receive(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Json(called): Json<CalledAgent>,
) -> Result<Json<Value>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    tokio::task::spawn_blocking(move || {
        dcc_infra::db::SqliteSessionRepo::open(&db_path)?.receive_called_agent(&called)
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(|error| HttpApiError::bad_request(error.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}
