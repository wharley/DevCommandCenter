//! The person's side of an agent's test (`crate::test_runs`): the card's
//! answers and its pictures.
use super::*;
use crate::browser_mcp_bridge::test_run_tools;
use crate::test_runs::{plain_code, shot_path, shots_folder, test_runs, Answered, TestAnswer};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AnswerInput {
    answer: TestAnswer,
}

pub(super) async fn answer(
    State(backend): State<Arc<HttpBackend>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(input): Json<AnswerInput>,
) -> Result<Json<Value>, HttpApiError> {
    reply(&backend, &id, input).await
}

pub(super) async fn reply(
    backend: &HttpBackend,
    id: &str,
    input: AnswerInput,
) -> Result<Json<Value>, HttpApiError> {
    match test_runs().answer(id, input.answer) {
        Some(Answered::Delivered) => {}
        Some(Answered::Stopped(live)) => test_run_tools::stop(&backend.sessions, *live).await,
        None => return Err(HttpApiError::Conflict("this test is no longer going on".into(), json!({}))),
    }
    Ok(Json(json!({ "ok": true })))
}

/// "Usar código": DCC types it on the page. It goes nowhere else, so this
/// has no `Debug` and no error repeats it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CodeInput {
    code: zeroize::Zeroizing<String>,
}

pub(super) async fn code(
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(input): Json<CodeInput>,
) -> Result<Json<Value>, HttpApiError> {
    code_given(&id, input)
}

pub(super) fn code_given(id: &str, input: CodeInput) -> Result<Json<Value>, HttpApiError> {
    let code = plain_code(&input.code)
        .ok_or_else(|| HttpApiError::bad_request("a code has 4 to 10 letters or digits"))?;
    if !test_runs().give_code(id, code) {
        return Err(HttpApiError::Conflict("this test asks for no code now".into(), json!({})));
    }
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn shot(
    State(backend): State<Arc<HttpBackend>>,
    axum::extract::Path((id, number)): axum::extract::Path<(String, u32)>,
) -> Result<Response, HttpApiError> {
    let gone = || HttpApiError::not_found("this picture is no longer kept");
    let path = shot_path(&shots_folder(backend.sessions.database_file()), &id, number)
        .ok_or_else(gone)?;
    let png = tokio::fs::read(path).await.map_err(|_| gone())?;
    Ok(([(axum::http::header::CONTENT_TYPE, "image/png")], png).into_response())
}
