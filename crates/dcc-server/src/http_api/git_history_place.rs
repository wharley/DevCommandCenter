//! What the "Histórico" tab and a commit read besides the log, for a task
//! this server owns. `POST /api/v1/git/history/place` returns three things:
//! - HEAD, so a commit made since the last read reloads the list, and the
//!   branch out (`HEAD` when detached), under the composer;
//! - the branch each worktree of the project has out, so another task's
//!   branch shows that task;
//! - how many commits HEAD has past the task's base.
//!
//! A paired desktop showing a task of this machine asks it here, as Orca's
//! `git.history` answers a remote worktree whole. A task of the desktop's
//! own computer is read from its disk.

use super::git_changes::task_checkout;
use super::*;
use dcc_infra::git_history;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/git/history/place", post(place))
        .route("/api/v1/git/history/avatars", post(avatars))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AvatarsBody {
    workspace_root: String,
    shas: Vec<String>,
}

/// `POST /api/v1/git/history/avatars`: the authors' pictures by commit,
/// from the forge of this checkout's remote (`gh` here), `{}` off GitHub.
async fn avatars(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<AvatarsBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let (root, shas) = (body.workspace_root, body.shas);
    let found = tokio::task::spawn_blocking(move || {
        git_history::commit_avatars(&root, &shas).unwrap_or_default()
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!(found)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaceBody {
    workspace_root: String,
    #[serde(default)]
    base: Option<String>,
}

async fn place(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<PlaceBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let root = body.workspace_root;
    let base = body.base.filter(|base| !base.trim().is_empty());
    let read = tokio::task::spawn_blocking(move || {
        let worktrees: Vec<Value> = git_history::worktree_branches(&root)
            .into_iter()
            .map(|(branch, path)| json!({ "branch": branch, "path": path }))
            .collect();
        json!({
            "head": git_history::read_head(&root),
            "branch": dcc_infra::workspace_git::resolve_current_branch_name(&root).ok(),
            "worktrees": worktrees,
            "ahead": base.as_deref().and_then(|base| git_history::commits_ahead(&root, base)),
        })
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(read))
}
