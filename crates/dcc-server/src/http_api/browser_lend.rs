//! The machine's end of its tasks' pages in the DCC Browser of a paired
//! computer (`browser_lend`), for that computer only, which hears the opens
//! and the operations on its channel (`browser_lend::stream`):
//! - `POST /api/v1/browser-lend/opens/:id` `{state, why?}`: what became of
//!   an open it was offered; `…/opened` `{workspaceId, sessionId,
//!   lifecycleToken}` completes it.
//! - `POST /api/v1/browser-lend/surface` `{workspaceId, sessionId?, url,
//!   client}` → `{lifecycleToken}`; `…/surface/:token/report` and `/close`.
//! - `POST /api/v1/browser-lend/ops/:id/reply`: an operation's answer.
//! - `POST /api/v1/browser-lend/control`, `/evidence/start`,
//!   `/evidence/read`, `/audit`: as the native app asks its own desktop.
//! - `GET /api/v1/browser-lend/ports/:workspace` → `{ports}`.

use axum::extract::DefaultBodyLimit;

use super::browser_bridge::{self, host};
use super::*;
use crate::browser_lend::borrowed::{borrowed, said_of, Holder};
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::db::SqliteWorkspaceRepo;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/browser-lend/opens/:id", post(said))
        .route("/api/v1/browser-lend/opens/:id/opened", post(opened))
        .route("/api/v1/browser-lend/surface", post(surface))
        .route("/api/v1/browser-lend/surface/:token/report", post(report))
        .route("/api/v1/browser-lend/surface/:token/close", post(close))
        // A snapshot's PNG (4 MB) comes back in base64.
        .route(
            "/api/v1/browser-lend/ops/:id/reply",
            post(reply).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route(
            "/api/v1/browser-lend/control",
            post(browser_bridge::control),
        )
        .route(
            "/api/v1/browser-lend/evidence/start",
            post(browser_bridge::evidence_start),
        )
        .route(
            "/api/v1/browser-lend/evidence/read",
            post(browser_bridge::evidence_read),
        )
        .route("/api/v1/browser-lend/audit", post(browser_bridge::audit))
        .route("/api/v1/browser-lend/ports/:workspace", get(ports))
}

#[derive(Deserialize)]
struct Word {
    state: String,
    #[serde(default)]
    why: Option<String>,
}

/// `{waiting: false}` when the agent no longer waits for this request.
async fn said(Path(id): Path<String>, Json(word): Json<Word>) -> Result<Json<Value>, HttpApiError> {
    let said =
        said_of(&word.state, word.why).ok_or_else(|| HttpApiError::bad_request("unknown state"))?;
    Ok(Json(json!({ "waiting": borrowed().said(&id, said) })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Opened {
    workspace_id: String,
    session_id: String,
    lifecycle_token: u64,
}

async fn opened(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
    Json(input): Json<Opened>,
) -> Result<Json<Value>, HttpApiError> {
    host(&backend)?
        .open_ack(
            id,
            input.workspace_id,
            input.session_id,
            input.lifecycle_token,
        )
        .await
        .map(Json)
        .map_err(HttpApiError::bad_request)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Surface {
    workspace_id: String,
    #[serde(default)]
    session_id: Option<String>,
    url: String,
    /// The running DCC there (`browser_lend::stream`).
    client: String,
}

async fn surface(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<Surface>,
) -> Result<Json<Value>, HttpApiError> {
    let session = input
        .session_id
        .clone()
        .unwrap_or_else(|| input.workspace_id.clone());
    let scope = (input.workspace_id.clone(), session);
    if !borrowed().may_attach(&scope) {
        return Err(HttpApiError::bad_request(
            "this conversation's page is open in this machine's own browser",
        ));
    }
    let host = host(&backend)?;
    let token = host
        .open(input.workspace_id, input.session_id, input.url)
        .await
        .map_err(HttpApiError::bad_request)?;
    let runtime = tokio::runtime::Handle::current();
    let close = Arc::new(move |token| {
        let closing = host.close(token);
        runtime.spawn(async move {
            let _ = closing.await;
        });
    });
    borrowed().lend(token, scope, &input.client, close);
    Ok(Json(json!({ "lifecycleToken": token })))
}

/// Only a page open on a computer: never one of this machine's browser.
fn lent(token: u64) -> Result<(), HttpApiError> {
    if borrowed().holder(token) == Holder::None {
        return Err(HttpApiError::bad_request("browser lifecycle is stale"));
    }
    Ok(())
}

async fn report(
    State(backend): State<Arc<HttpBackend>>,
    Path(token): Path<u64>,
    Json(input): Json<PageReport>,
) -> Result<Json<Value>, HttpApiError> {
    lent(token)?;
    if let PageReport::Visibility { visible } = &input {
        borrowed().saw(token, *visible);
    }
    host(&backend)?
        .report(token, input)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

async fn close(
    State(backend): State<Arc<HttpBackend>>,
    Path(token): Path<u64>,
) -> Result<Json<Value>, HttpApiError> {
    lent(token)?;
    borrowed().closed(token);
    host(&backend)?
        .close(token)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

async fn reply(Path(op): Path<u64>, Json(input): Json<BridgeReply>) -> Json<Value> {
    borrowed().answered(op);
    Json(json!({ "delivered": native_browser_bridge().reply(op, input) }))
}

/// The ports the task's own servers listen on.
async fn ports(
    State(config): State<Arc<RwLock<HttpConfig>>>,
    Path(workspace): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    let repo = SqliteWorkspaceRepo::open(&config.read().await.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let workspace = repo
        .get_workspace(&WorkspaceId(workspace))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .ok_or_else(|| HttpApiError::NotFound("Workspace não encontrado.".into()))?;
    let root = workspace.worktree_path.unwrap_or(workspace.root_path);
    let ports = tokio::task::spawn_blocking(move || {
        crate::browser_lend::listening::ports_in(std::path::Path::new(&root))
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({ "ports": ports })))
}
