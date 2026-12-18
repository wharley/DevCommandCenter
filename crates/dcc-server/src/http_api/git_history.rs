//! B5 over HTTP: the "Histórico" tab's pages, a commit and its files on the
//! stage, a file's blame in the editor, and the actions on a commit. Reads
//! run off the async runtime; actions go through the desktop's checkout
//! lock. Only a task's checkout is accepted.
use super::git_changes::task_checkout;
use super::*;
use dcc_core::domain::git_history::{CommitAction, LogQuery};
use dcc_infra::git_history;
use dcc_tauri::commands::git_history_actions;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LogBody {
    workspace_root: String,
    #[serde(flatten)]
    query: LogQuery,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommitBody {
    workspace_root: String,
    sha: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommitFileBody {
    workspace_root: String,
    sha: String,
    path: String,
    #[serde(default)]
    old_path: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BlameBody {
    workspace_root: String,
    path: String,
    /// The editor's text; none blames the file on disk.
    #[serde(default)]
    contents: Option<String>,
    /// An older commit to blame instead.
    #[serde(default)]
    revision: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ActionBody {
    workspace_root: String,
    sha: String,
    action: CommitAction,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AbortBody {
    workspace_root: String,
    action: CommitAction,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BranchBody {
    workspace_root: String,
    name: String,
    sha: String,
}

/// A path inside the checkout, as git names it.
fn relative(path: &str) -> Result<String, HttpApiError> {
    let path = path.trim();
    let escapes = std::path::Path::new(path)
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)));
    if path.is_empty() || escapes {
        return Err(HttpApiError::bad_request("not a path in the checkout"));
    }
    Ok(path.to_string())
}

/// Runs a git read off the runtime and answers it as JSON.
async fn read<T, F>(
    backend: &HttpBackend,
    root: String,
    job: F,
) -> Result<Json<Value>, HttpApiError>
where
    T: serde::Serialize + Send + 'static,
    F: FnOnce(&str) -> Result<T, String> + Send + 'static,
{
    task_checkout(backend, &root).await?;
    let answer = tokio::task::spawn_blocking(move || job(&root))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!(answer)))
}

/// `POST /api/v1/git/history/log`
pub(super) async fn log(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<LogBody>,
) -> Result<Json<Value>, HttpApiError> {
    let query = body.query;
    read(&backend, body.workspace_root, move |root| {
        git_history::read_log(root, &query)
    })
    .await
}

/// `POST /api/v1/git/history/commit`: the commit, with its page on the
/// forge (`webUrl`) for a desktop that cannot read this checkout's remote.
pub(super) async fn commit(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<CommitBody>,
) -> Result<Json<Value>, HttpApiError> {
    let sha = body.sha;
    read(&backend, body.workspace_root, move |root| {
        let mut answer = json!(git_history::read_commit(root, &sha)?);
        answer["webUrl"] = json!(git_history::commit_web_url(root, &sha));
        Ok(answer)
    })
    .await
}

/// `POST /api/v1/git/history/commit-file`
pub(super) async fn commit_file(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<CommitFileBody>,
) -> Result<Json<Value>, HttpApiError> {
    let path = relative(&body.path)?;
    let old_path = body.old_path.as_deref().map(relative).transpose()?;
    let sha = body.sha;
    read(&backend, body.workspace_root, move |root| {
        git_history::read_commit_file(root, &sha, &path, old_path.as_deref())
    })
    .await
}

/// `POST /api/v1/git/history/blame`
pub(super) async fn blame(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<BlameBody>,
) -> Result<Json<Value>, HttpApiError> {
    let path = relative(&body.path)?;
    let (contents, revision) = (body.contents, body.revision);
    read(&backend, body.workspace_root, move |root| {
        git_history::read_blame(root, &path, contents.as_deref(), revision.as_deref())
    })
    .await
}

/// `POST /api/v1/git/history/action`: cherry-pick or revert in the task.
pub(super) async fn action(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<ActionBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let outcome = git_history_actions::commit_action_with_state(
        &backend.workspace,
        &body.workspace_root,
        body.sha,
        body.action,
    )
    .await
    .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!(outcome)))
}

/// `POST /api/v1/git/history/abort`: back to before a stopped action.
pub(super) async fn abort(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<AbortBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    git_history_actions::abort_commit_action_with_state(
        &backend.workspace,
        &body.workspace_root,
        body.action,
    )
    .await
    .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/v1/git/history/branch`: "Criar branch aqui".
pub(super) async fn branch(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<BranchBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    git_history_actions::create_branch_with_state(
        &backend.workspace,
        &body.workspace_root,
        body.name,
        body.sha,
    )
    .await
    .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct StartAtBody {
    workspace_id: String,
    sha: String,
}

/// `POST /api/v1/git/history/start-at`: "Nova tarefa daqui". The task just
/// created moves to the commit; only a task's own worktree, never a
/// project's checkout.
pub(super) async fn start_at(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<StartAtBody>,
) -> Result<Json<Value>, HttpApiError> {
    use dcc_core::domain::workspace::WorkspaceId;
    use dcc_core::ports::repository::WorkspaceRepo;
    let repo = dcc_infra::db::SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let worktree = repo
        .get_workspace(&WorkspaceId(body.workspace_id))
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .and_then(|workspace| workspace.worktree_path)
        .ok_or_else(|| HttpApiError::bad_request("not a task with its own worktree"))?;
    git_history_actions::start_at_with_state(&backend.workspace, &worktree, body.sha)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /api/v1/git/history/finish`: "Concluir" after the conflicts.
pub(super) async fn finish(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<AbortBody>,
) -> Result<Json<Value>, HttpApiError> {
    task_checkout(&backend, &body.workspace_root).await?;
    let outcome = git_history_actions::finish_commit_action_with_state(
        &backend.workspace,
        &body.workspace_root,
        body.action,
    )
    .await
    .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!(outcome)))
}
