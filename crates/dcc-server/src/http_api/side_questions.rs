//! Side questions over HTTP ("À parte", `/btw`): open one about a
//! conversation, ask it more, close it. The app reads the list and the
//! answers from the database, as it reads the conversation, and asks a
//! machine for them when the task lives there.
use super::*;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AskBody {
    prompt: String,
}

/// `GET /api/v1/sessions/:session_id/side-questions`: the conversation's,
/// oldest first and where each one's events end (`lastSeq`), for another
/// DCC whose task lives here; what they said comes by `/sessions/:id/events`.
pub(super) async fn list(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Path(session_id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let list = tokio::task::spawn_blocking(move || {
        let repo = dcc_infra::db::SqliteSessionRepo::open_read_only(&db_path)?;
        repo.list_side_questions(&session_id)?
            .into_iter()
            .map(|question| {
                let id = SessionId(question.session_id.clone());
                let mut row = json!(question);
                row["lastSeq"] = json!(repo.last_event_sequence_sync(&id)?);
                Ok(row)
            })
            .collect::<dcc_core::Result<Vec<Value>>>()
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({ "sideQuestions": list })))
}

/// `POST /api/v1/sessions/:session_id/side-questions`: opens a side question
/// about the conversation and sends its first turn.
pub(super) async fn start(
    State(backend): State<Arc<HttpBackend>>,
    Path(session_id): Path<String>,
    Json(body): Json<AskBody>,
) -> Result<Json<Value>, HttpApiError> {
    let side = backend
        .sessions
        .start_side_question(&SessionId(session_id), &body.prompt)
        .await
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?;
    Ok(Json(json!({ "sessionId": side.0 })))
}

/// `POST /api/v1/side-questions/:session_id/turns`: asks the side question
/// something more (queued after its open turn).
pub(super) async fn ask(
    State(backend): State<Arc<HttpBackend>>,
    Path(session_id): Path<String>,
    Json(body): Json<AskBody>,
) -> Result<Json<Value>, HttpApiError> {
    backend
        .sessions
        .ask_side_question(&SessionId(session_id), &body.prompt)
        .await
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/v1/side-questions/:session_id/close`: closes and deletes it.
pub(super) async fn close(
    State(backend): State<Arc<HttpBackend>>,
    Path(session_id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    backend
        .sessions
        .close_side_question(&SessionId(session_id))
        .await
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}
