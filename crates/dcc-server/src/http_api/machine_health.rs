//! `GET /api/v1/machine/health` (`crate::machine_health`): this machine's
//! processor, memory, disk, how pressed they are and each task's memory, for
//! its page and the sidebar's warning. `POST …/stop` ends a task's
//! processes ("Parar"). Only the operator and a paired desktop ask.
use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machine/health", get(read))
        .route("/api/v1/machine/health/stop", post(stop))
}

fn health(
    backend: &HttpBackend,
) -> Result<Arc<crate::machine_health::MachineHealth>, HttpApiError> {
    backend
        .machine_health
        .get()
        .cloned()
        .ok_or_else(|| HttpApiError::not_found("the machine's health is not available"))
}

async fn read(State(backend): State<Arc<HttpBackend>>) -> Result<Json<Value>, HttpApiError> {
    let health = health(&backend)?;
    let read = tokio::task::spawn_blocking(move || health.read())
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::internal)?;
    Ok(Json(json!(read)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StopInput {
    workspace_id: String,
}

async fn stop(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<StopInput>,
) -> Result<Json<Value>, HttpApiError> {
    let health = health(&backend)?;
    let stopped = tokio::task::spawn_blocking(move || health.stop(&input.workspace_id))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::internal)?;
    Ok(Json(json!({ "stopped": stopped })))
}
