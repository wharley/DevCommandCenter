//! `/api/v1/machine/always-on` (`crate::always_on`): the paired desktop's
//! "Sempre ligados" for this machine. Not found where this server keeps
//! none, as on a DCC older than it.

use super::*;
use crate::always_on::{self, Keeper, Listed, Question, Wanted};

const PATH: &str = "/api/v1/machine/always-on";

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route(PATH, get(list).post(save))
        .route(&format!("{PATH}/check"), post(check))
        .route(&format!("{PATH}/:id/on"), post(on))
        .route(&format!("{PATH}/:id/off"), post(off))
        .route(&format!("{PATH}/:id/remove"), post(remove))
        .route(&format!("{PATH}/:id/output"), get(output))
}

pub(super) fn keeper() -> Result<Arc<Keeper>, HttpApiError> {
    always_on::shared()
        .ok_or_else(|| HttpApiError::not_found("Este DCC não mantém nada sempre ligado."))
}

async fn list() -> Result<Json<Value>, HttpApiError> {
    Ok(Json(json!({ "items": keeper()?.list() })))
}

async fn check(Json(question): Json<Question>) -> Result<Json<Value>, HttpApiError> {
    let keeper = keeper()?;
    Ok(Json(json!(keeper.check(&question))))
}

async fn save(Json(wanted): Json<Wanted>) -> Result<Json<Listed>, HttpApiError> {
    keeper()?
        .save(wanted)
        .await
        .map(Json)
        .map_err(HttpApiError::bad_request)
}

async fn on(Path(id): Path<String>) -> Result<Json<Listed>, HttpApiError> {
    turn(id, true).await
}

async fn off(Path(id): Path<String>) -> Result<Json<Listed>, HttpApiError> {
    turn(id, false).await
}

async fn turn(id: String, on: bool) -> Result<Json<Listed>, HttpApiError> {
    keeper()?
        .turn(&id, on)
        .await
        .map(Json)
        .map_err(HttpApiError::bad_request)
}

async fn remove(Path(id): Path<String>) -> Result<Json<Value>, HttpApiError> {
    keeper()?
        .remove(&id)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

async fn output(Path(id): Path<String>) -> Result<Json<Value>, HttpApiError> {
    keeper()?
        .lines(&id)
        .map(|lines| Json(json!({ "lines": lines })))
        .ok_or_else(|| HttpApiError::not_found("Isso não existe mais nesta máquina."))
}
