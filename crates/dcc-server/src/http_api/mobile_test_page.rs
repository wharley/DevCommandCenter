//! A waiting test's page on the phone (`test_page`): its picture, what the
//! person does on it, and leaving it.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use dcc_core::ports::SessionRepo;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{Arc, HttpApiError, HttpBackend, HttpState, SessionId};
use crate::test_page::{self, Gone, Touch};
use crate::test_runs::test_runs;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route(
        "/api/v1/mobile/sessions/:session_id/tests/:id/page",
        get(look).post(touch).delete(leave),
    )
}

fn gone(why: Gone) -> HttpApiError {
    match why {
        Gone::NotWaiting => HttpApiError::Conflict(
            "this test no longer waits for the person".into(),
            json!({}),
        ),
        Gone::Closed => HttpApiError::Refused(
            "page_closed",
            "the test's page is closed".into(),
            json!({}),
        ),
    }
}

async fn workspace_of(backend: &HttpBackend, session: &str) -> Result<String, HttpApiError> {
    let session = SessionId(session.to_string());
    let known = SessionRepo::get_session(&backend.sessions, &session)
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    known
        .map(|session| session.workspace_id.0)
        .ok_or_else(|| HttpApiError::not_found("this conversation is gone"))
}

#[derive(Deserialize)]
struct Look {
    #[serde(default)]
    after: u64,
    width: u32,
    height: u32,
    /// Which screen asks: two phones may show the same page.
    #[serde(default)]
    screen: String,
}

async fn look(
    State(backend): State<Arc<HttpBackend>>,
    Path((session, id)): Path<(String, String)>,
    Query(asked): Query<Look>,
) -> Result<Json<Value>, HttpApiError> {
    let workspace = workspace_of(&backend, &session).await?;
    test_page::look(
        &workspace,
        &session,
        &id,
        asked.after,
        &asked.screen,
        (asked.width, asked.height),
    )
    .await
    .map(Json)
    .map_err(gone)
}

#[derive(Deserialize)]
struct Touches {
    touches: Vec<Touch>,
}

async fn touch(
    Path((session, id)): Path<(String, String)>,
    Json(input): Json<Touches>,
) -> Result<Json<Value>, HttpApiError> {
    if !test_page::fits(&input.touches) {
        return Err(HttpApiError::bad_request("too much at once"));
    }
    test_page::touch(&session, &id, input.touches)
        .await
        .map(Json)
        .map_err(gone)
}

async fn leave(
    Path((session, id)): Path<(String, String)>,
) -> Result<Json<Value>, HttpApiError> {
    if test_runs().of(&id, &session).is_some() {
        test_page::leave(&id).await;
    }
    Ok(Json(json!({ "ok": true })))
}
