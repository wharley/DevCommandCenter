//! The machine's end of the simulator a Mac lends it (`device_lend`), for
//! that Mac only (it is paired with this machine), which hears the calls on
//! its channel (`device_lend::stream`):
//! - `POST /api/v1/device-lend/calls/:id` `{taken: true}` or `{result}`.
//! - `POST /api/v1/device-lend/panel` `{open}`: whether the person has the
//!   simulator on screen there.

use axum::extract::DefaultBodyLimit;

use super::*;
use crate::device_lend::borrowed::borrowed;

/// A screenshot of a large iPad, in base64.
const LARGEST_ANSWER: usize = 24 * 1024 * 1024;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/device-lend/calls/:id",
            post(answer).layer(DefaultBodyLimit::max(LARGEST_ANSWER)),
        )
        .route("/api/v1/device-lend/panel", post(panel))
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    taken: bool,
    #[serde(default)]
    result: Option<Value>,
}

/// `{waiting: false}` when the agent no longer waits for this call.
async fn answer(Path(id): Path<String>, Json(answer): Json<Answer>) -> Json<Value> {
    let waiting = match answer.result {
        Some(result) => borrowed().answered(&id, result),
        None => answer.taken && borrowed().taken(&id),
    };
    Json(json!({ "waiting": waiting }))
}

#[derive(Deserialize)]
struct Panel {
    open: bool,
}

async fn panel(Json(panel): Json<Panel>) -> Json<Value> {
    if !crate::device_tools::has_host() {
        dcc_tauri::device_routing::set_device_panel_open(panel.open);
    }
    Json(json!({ "ok": true }))
}
