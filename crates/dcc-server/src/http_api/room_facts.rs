//! `GET /api/v1/sessions/:id/room-facts`: what an agent's conversation here
//! shows besides its events, for the paired desktop's Agentes page
//! (`crate::room_facts`).

use super::*;
use crate::room_facts::RoomFacts;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/sessions/:session_id/room-facts", get(facts))
}

async fn facts(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Path(session_id): Path<String>,
) -> Result<Json<RoomFacts>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let read = tokio::task::spawn_blocking(move || {
        let sessions = dcc_infra::db::SqliteSessionRepo::open_read_only(&db_path)
            .map_err(|error| error.to_string())?;
        crate::room_facts::read(&sessions, &session_id)
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(HttpApiError::internal)?;
    Ok(Json(read))
}
