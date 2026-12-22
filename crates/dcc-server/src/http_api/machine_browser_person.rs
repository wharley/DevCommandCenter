//! The person's side of a task's page on this machine, from another
//! computer's Browser panel (its picture comes as a subscription,
//! `machine_browser_host::stream`): what they do on it, the files they pick
//! for a file field, and the downloads they save.

use axum::extract::Path;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{HttpApiError, HttpState};
use crate::machine_browser_host::{ask, files_limit, Act, Command};

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machine/browser/act", post(act))
        .route(
            "/api/v1/machine/browser/files",
            post(files).layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/api/v1/machine/browser/control", post(control))
        .route("/api/v1/machine/browser/downloads/:id", get(download))
}

fn no_browser() -> HttpApiError {
    HttpApiError::not_found("this machine runs no browser".to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActInput {
    workspace_id: String,
    session_id: String,
    acts: Vec<Act>,
}

async fn act(Json(input): Json<ActInput>) -> Result<Json<Value>, HttpApiError> {
    let scope = (input.workspace_id, input.session_id);
    let acts = input.acts;
    ask(|reply| Command::Act { scope, acts, reply })
        .await
        .ok_or_else(no_browser)?
        .map(Json)
        .map_err(HttpApiError::bad_request)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ControlInput {
    workspace_id: String,
    session_id: String,
    #[serde(default)]
    armed: Option<bool>,
}

async fn control(Json(input): Json<ControlInput>) -> Result<Json<Value>, HttpApiError> {
    let scope = (input.workspace_id, input.session_id);
    let armed = input.armed;
    ask(|reply| Command::Control {
        scope,
        armed,
        reply,
    })
    .await
    .ok_or_else(no_browser)?
    .map(Json)
    .map_err(HttpApiError::bad_request)
}

#[derive(Deserialize)]
struct FileInput {
    name: String,
    /// Base64 of the file.
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilesInput {
    workspace_id: String,
    session_id: String,
    /// The file field, as the page's `fileChooser` named it.
    chooser: i64,
    files: Vec<FileInput>,
}

fn too_large() -> HttpApiError {
    HttpApiError::bad_request(format!(
        "files over {} MB do not go to the page",
        files_limit() / (1024 * 1024)
    ))
}

async fn files(Json(input): Json<FilesInput>) -> Result<Json<Value>, HttpApiError> {
    let mut total = 0;
    let mut files = Vec::new();
    for file in input.files {
        // Base64 is 4 characters for 3 bytes: refused before decoding.
        total += file.data.len() / 4 * 3;
        if total > files_limit() + 3 {
            return Err(too_large());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(file.data.trim())
            .map_err(|_| HttpApiError::bad_request("a file came broken".to_string()))?;
        files.push((file.name, bytes));
    }
    let scope = (input.workspace_id, input.session_id);
    let chooser = input.chooser;
    ask(|reply| Command::Files {
        scope,
        chooser,
        files,
        reply,
    })
    .await
    .ok_or_else(no_browser)?
    .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

async fn download(Path(id): Path<String>) -> Result<Json<Value>, HttpApiError> {
    let (name, path) = ask(|reply| Command::Download { id, reply })
        .await
        .ok_or_else(no_browser)?
        .ok_or_else(|| HttpApiError::not_found("no such download".to_string()))?;
    let size = tokio::fs::metadata(&path)
        .await
        .map_err(|_| HttpApiError::not_found("the download is gone".to_string()))?
        .len();
    if size as usize > files_limit() {
        return Err(too_large());
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({
        "name": name,
        "data": base64::engine::general_purpose::STANDARD.encode(bytes),
    })))
}
