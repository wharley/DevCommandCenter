//! "Remover" on a watch from the agent's page (`agent_watch`). The agent
//! asks for watches itself with `dcc_watch`; the app reads them from the
//! database. The phone never has it: the relay does not forward `/api/v1/agents/`.
use super::*;

pub(super) async fn delete(
    State(backend): State<Arc<HttpBackend>>,
    Path((agent_id, watch_id)): Path<(String, String)>,
) -> Result<Json<Value>, HttpApiError> {
    let changed = backend
        .sessions
        .delete_agent_watch(agent_id.trim(), watch_id.trim())
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?;
    if changed {
        Ok(Json(json!({ "ok": true })))
    } else {
        Err(HttpApiError::not_found("watch not found"))
    }
}
