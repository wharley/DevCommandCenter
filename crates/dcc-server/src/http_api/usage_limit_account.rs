//! "Continuar com <conta>" on a task stopped by its plan's usage limit: the
//! task moves to another account of its provider and continues where it
//! stopped. Always a click of the person's; the automatic resume never
//! switches accounts.
use super::*;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OnAccountBody {
    /// `None` is the system login ("Padrão").
    #[serde(default)]
    account_id: Option<String>,
}

/// `POST /api/v1/sessions/:session_id/usage-limit/resume-on-account`
pub(super) async fn resume(
    State(backend): State<Arc<HttpBackend>>,
    Path(session_id): Path<String>,
    Json(body): Json<OnAccountBody>,
) -> Result<Json<Value>, HttpApiError> {
    let turn_id = backend
        .sessions
        .resume_after_usage_limit_on_account(&SessionId(session_id), body.account_id)
        .await
        .map_err(|error| match error {
            dcc_core::CoreError::InvalidInput(message) => HttpApiError::BadRequest(message),
            error => classify_session_error(error.to_string()),
        })?;
    Ok(Json(json!({ "turnId": turn_id.0 })))
}
