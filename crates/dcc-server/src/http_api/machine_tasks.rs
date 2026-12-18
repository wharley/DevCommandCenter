//! Tasks on a machine, for the app on this computer: asking one of its
//! API's calls, and creating a task there. `POST /api/v1/machines/:id/tasks`
//! runs the machine's own `POST /api/v1/workspaces/create` (the creation
//! "Nova tarefa" runs locally) and reads its list again, so the task shows
//! here at once. Nothing of the task is kept here: its machine is asked for
//! it (`machine_lists`, `machine_forward`).
use std::time::Duration;

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machines/:id/tasks", post(create))
}

pub(super) fn operator(
    device: &Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<(), HttpApiError> {
    if device.is_some() {
        return Err(HttpApiError::Forbidden(
            "paired devices cannot reach other machines".into(),
        ));
    }
    Ok(())
}

/// An id as it goes in a path: the machine's ids are UUIDs, and anything
/// else is refused instead of escaped.
pub(super) fn id(value: &str) -> Result<&str, String> {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    plain
        .then_some(value)
        .ok_or_else(|| "unexpected id".to_string())
}

/// One JSON call of the machine's API; anything but 2xx is its error.
pub(super) async fn machine_json(
    backend: &HttpBackend,
    machine_id: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    machine_json_within(backend, machine_id, method, path, body, CALL).await
}

/// A call to the machine here; a clone gets longer (`machine_clone`).
const CALL: Duration = Duration::from_secs(120);

pub(super) async fn machine_json_within(
    backend: &HttpBackend,
    machine_id: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
    deadline: Duration,
) -> Result<Value, String> {
    let mut headers = std::collections::BTreeMap::new();
    headers.insert("accept".to_string(), "application/json".to_string());
    let payload = match body {
        Some(body) => {
            headers.insert("content-type".to_string(), "application/json".to_string());
            body.to_string().into_bytes()
        }
        None => Vec::new(),
    };
    let answer = backend
        .machines()
        .request_within(machine_id, method, path, headers, payload, deadline)
        .await
        .map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
    if (200..300).contains(&answer.status) {
        return Ok(value);
    }
    Err(value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("the machine answered {}", answer.status)))
}

/// The new task's id in the machine's answer to its creation.
pub(super) fn created_workspace(answer: &Value) -> Option<String> {
    answer
        .get("workspaceId")
        .and_then(Value::as_str)
        .filter(|workspace| id(workspace).is_ok())
        .map(str::to_string)
}

async fn create(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(machine_id): Path<String>,
    Json(input): Json<Value>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    // The machine's own creation, with the fields "Nova tarefa" sends.
    let answer = machine_json(
        &backend,
        &machine_id,
        "POST",
        "/api/v1/workspaces/create",
        Some(&input),
    )
    .await
    .map_err(HttpApiError::BadGateway)?;
    created_there(&backend, machine_id, answer).await
}

/// A task the machine just created: its list read again before this
/// answers, so the task is listed here already.
pub(super) async fn created_there(
    backend: &Arc<HttpBackend>,
    machine_id: String,
    answer: Value,
) -> Result<Json<Value>, HttpApiError> {
    created_workspace(&answer)
        .ok_or_else(|| HttpApiError::BadGateway("the machine created no task".into()))?;
    // Not read: the follower brings it on its next read.
    super::machine_lists::read_list(backend, &machine_id).await;
    Ok(Json(answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_that_is_not_plain_never_reaches_a_path() {
        assert_eq!(id("0b7c-ab_1"), Ok("0b7c-ab_1"));
        assert!(id("a/../b").is_err());
        assert!(id("a?x=1").is_err());
        assert!(id("").is_err());
    }

    #[test]
    fn a_created_task_is_read_from_the_machines_answer() {
        let answer = json!({ "workspaceId": "w-1", "setupReport": null, "setupHints": [] });
        assert_eq!(created_workspace(&answer).as_deref(), Some("w-1"));
        assert_eq!(created_workspace(&json!({ "workspaceId": "../x" })), None);
        assert_eq!(created_workspace(&json!({})), None);
    }
}
