//! `GET /api/v1/tasks/:id/conversation`: a task's conversation as this
//! computer reads it, for another DCC whose task lives here
//! (`crate::task_conversation`). Its events come by `/sessions/:id/events`.

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/tasks/:id/conversation", get(conversation))
}

#[derive(Debug, Deserialize)]
struct ConversationQuery {
    session: Option<String>,
}

async fn conversation(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Path(task): Path<String>,
    Query(query): Query<ConversationQuery>,
) -> Result<Json<crate::task_conversation::TaskConversation>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let wanted = query.session.filter(|id| !id.trim().is_empty());
    let read = tokio::task::spawn_blocking(move || {
        crate::task_conversation::read(&db_path, &task, wanted.as_deref())
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(HttpApiError::internal)?;
    Ok(Json(read))
}
