//! `GET`/`PUT /api/v1/machine/screen-only` (`crate::screen_only`): whether
//! this computer is only a screen for its machines, for the Máquinas page,
//! "Nova tarefa" and the phone; and the guard the task and turn routes ask.
use super::*;
use crate::screen_only::{self, ScreenOnly};

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machine/screen-only", get(read).put(write))
}

fn app_data_dir(backend: &HttpBackend) -> std::path::PathBuf {
    backend
        .workspace
        .db_path
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default()
}

/// Refuses starting an agent here while this computer is only a screen.
pub(super) fn guard(backend: &HttpBackend) -> Result<(), HttpApiError> {
    if screen_only::load(&app_data_dir(backend)).on {
        return Err(HttpApiError::Refused(
            "screen_only",
            screen_only::REFUSAL.into(),
            Value::Null,
        ));
    }
    Ok(())
}

async fn read(State(backend): State<Arc<HttpBackend>>) -> Json<Value> {
    Json(json!(screen_only::load(&app_data_dir(&backend))))
}

async fn write(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(input): Json<ScreenOnly>,
) -> Result<Json<Value>, HttpApiError> {
    // The person at this computer decides; a phone only reads it.
    if device.is_some() {
        return Err(HttpApiError::Forbidden(
            "only this computer turns it on or off".into(),
        ));
    }
    screen_only::save(&app_data_dir(&backend), &input)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!(input)))
}
