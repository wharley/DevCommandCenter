//! The attachments' folder as the server keeps it: what is swept and
//! measured, and `/api/v1/machine/uploads` (`crate::uploads`): the files a paired
//! desktop's prompts name, arriving in pieces before the prompt does
//! (`machine_files` on that desktop). A paired phone never reaches these
//! (`remote_connector::path_allowed_for`); it has its own small ones.

use axum::body::Bytes;
use dcc_infra::workspace_cleanup::WorkspaceCleanupScanOutput;

use super::*;
use crate::uploads::{self, Refused, Uploads};

pub(super) const PATH: &str = "/api/v1/machine/uploads";
/// How often what no conversation names any more is looked for.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(12 * 60 * 60);

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route(PATH, post(begin))
        .route(
            &format!("{PATH}/:id/bytes"),
            post(append).layer(DefaultBodyLimit::max(uploads::PIECE + 1024)),
        )
        .route(&format!("{PATH}/:id/finish"), post(finish))
        .route(&format!("{PATH}/:id/keep"), post(keep))
        .route(&format!("{PATH}/:id/cancel"), post(cancel))
}

fn refused(why: Refused) -> HttpApiError {
    let (code, message) = match why {
        Refused::TooLarge => ("too_large", "o limite é 2 GB".to_string()),
        Refused::NoSpace => ("no_space", "falta espaço no disco da máquina".to_string()),
        Refused::Gone => return HttpApiError::not_found("upload is gone"),
        Refused::Wrong => ("wrong", "o arquivo chegou diferente".to_string()),
        Refused::Failed(error) => ("failed", error),
    };
    HttpApiError::Refused(code, message, Value::Null)
}

/// The disk's work off the server's threads.
async fn on_disk<T: Send + 'static>(
    work: impl FnOnce(&'static Uploads) -> Result<T, Refused> + Send + 'static,
) -> Result<T, HttpApiError> {
    let uploads =
        uploads::shared().ok_or_else(|| HttpApiError::internal("HOME is not set".to_string()))?;
    tokio::task::spawn_blocking(move || work(uploads))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(refused)
}

#[derive(Deserialize)]
struct Begin {
    name: String,
    size: u64,
}

async fn begin(Json(input): Json<Begin>) -> Result<Json<Value>, HttpApiError> {
    let id = on_disk(move |uploads| uploads.begin(&input.name, input.size)).await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
struct At {
    offset: u64,
}

async fn append(
    Path(id): Path<String>,
    Query(at): Query<At>,
    bytes: Bytes,
) -> Result<Json<Value>, HttpApiError> {
    let here = on_disk(move |uploads| uploads.append(&id, at.offset, &bytes)).await?;
    Ok(Json(json!({ "received": here })))
}

#[derive(Deserialize)]
struct Sum {
    sha256: String,
}

async fn finish(
    Path(id): Path<String>,
    Json(input): Json<Sum>,
) -> Result<Json<Value>, HttpApiError> {
    let path = on_disk(move |uploads| uploads.finish(&id, &input.sha256)).await?;
    Ok(Json(json!({ "path": path.to_string_lossy() })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Owner {
    session_id: String,
}

async fn keep(
    Path(id): Path<String>,
    Json(input): Json<Owner>,
) -> Result<Json<Value>, HttpApiError> {
    on_disk(move |uploads| uploads.keep(&id, &input.session_id)).await?;
    Ok(Json(json!({ "kept": true })))
}

async fn cancel(Path(id): Path<String>) -> Result<Json<Value>, HttpApiError> {
    on_disk(move |uploads| {
        uploads.cancel(&id);
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "canceled": true })))
}

/// Removes the files of conversations that are gone. A database that does
/// not answer removes nothing.
pub(super) fn sweep(db_path: PathBuf) {
    if let Some(uploads) = kept(&db_path) {
        if let Err(error) = sweep_in(uploads, &db_path) {
            eprintln!("[DCC] attachments not swept: {error}");
        }
    }
}

/// The folder, when there is something in it of this database's.
fn kept(db_path: &FsPath) -> Option<&'static Uploads> {
    uploads::shared().filter(|uploads| uploads.any() && uploads.of(db_path))
}

fn sweep_in(uploads: &Uploads, db_path: &FsPath) -> rusqlite::Result<()> {
    let sessions: std::collections::HashSet<String> = sessions(db_path)?.into_keys().collect();
    if uploads.any_without(&sessions) {
        let names = super::attachments_named::read(db_path)?;
        uploads.adopt(&names.by);
        uploads.sweep(&sessions, &names.waiting, std::time::SystemTime::now());
    }
    Ok(())
}

/// Adds to each task what its conversations' files take: they go with it.
pub(super) fn measure(db_path: &FsPath, scan: &mut WorkspaceCleanupScanOutput) {
    let Some(uploads) = kept(db_path) else {
        return;
    };
    let sizes = match sizes_in(uploads, db_path) {
        Ok(sizes) => sizes,
        Err(error) => return eprintln!("[DCC] attachments not measured: {error}"),
    };
    for task in &mut scan.workspaces {
        let bytes = sizes.get(&task.workspace_id).copied().unwrap_or_default();
        task.bytes += bytes;
        scan.total_bytes += bytes;
    }
}

fn sizes_in(
    uploads: &Uploads,
    db_path: &FsPath,
) -> rusqlite::Result<std::collections::HashMap<String, u64>> {
    let sessions = sessions(db_path)?;
    if uploads.any_without(&sessions.keys().cloned().collect()) {
        uploads.adopt(&super::attachments_named::read(db_path)?.by);
    }
    Ok(uploads.sizes(&sessions))
}

/// Every conversation, with the task it is of.
fn sessions(db_path: &FsPath) -> rusqlite::Result<std::collections::HashMap<String, String>> {
    let conn = super::attachments_named::open(db_path)?;
    let mut read = conn.prepare("SELECT id, workspace_id FROM dcc_sessions")?;
    let ids = read
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect();
    ids
}

/// At the start, then twice a day. First, what the messages still have in
/// the temp folder comes in: the next restart would take it.
pub(super) fn sweep_always(db_path: PathBuf) {
    tokio::spawn(async move {
        let named = db_path.clone();
        let _ = tokio::task::spawn_blocking(move || super::attachments_named::read(&named)).await;
        loop {
            let db_path = db_path.clone();
            let _ = tokio::task::spawn_blocking(move || sweep(db_path)).await;
            tokio::time::sleep(SWEEP_EVERY).await;
        }
    });
}
