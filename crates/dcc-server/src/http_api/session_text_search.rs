//! `GET /api/v1/session-search?q=&limit=`: the full-text search over this
//! computer's conversations ("Sessões passadas"), for another DCC that
//! searches its own and each machine's. (`/sessions/search` is the phone's
//! list of recent conversations.)

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/session-search", get(search))
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default = "most")]
    limit: usize,
}

fn most() -> usize {
    40
}

async fn search(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Value>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let found = tokio::task::spawn_blocking(move || {
        dcc_infra::db::SqliteSessionRepo::open_read_only(&db_path)?
            .search_sessions(&query.q, query.limit)
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({ "sessions": found })))
}
