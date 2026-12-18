//! `POST /api/v1/rules/checkout`: what the end-of-turn rules check reads in
//! a task's checkout this server owns: the project's rules (the checkout's
//! own, else the ones not committed yet in the project's folder) and the
//! files not committed. A paired desktop asks it for a task of this
//! machine; it decides there, as it does for one of its own.

use super::*;
use dcc_infra::{db::SqliteWorkspaceRepo, project_rules, workspace_git};

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/rules/checkout", post(checkout))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckoutBody {
    workspace_root: String,
}

async fn checkout(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<CheckoutBody>,
) -> Result<Json<Value>, HttpApiError> {
    let repo = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let workspace = workspace_git::find_workspace_by_root(&repo, &body.workspace_root)
        .await
        .map_err(HttpApiError::internal)?
        .ok_or_else(|| HttpApiError::bad_request("not a task's checkout"))?;
    let root = body.workspace_root;
    let project = workspace.root_path;
    let read = tokio::task::spawn_blocking(move || {
        let rules = project_rules::load_rules(project_rules::rules_source(&root, &project));
        let present: Vec<String> = workspace_git::read_rail_git_status(&root)
            .map(|status| {
                status
                    .staged
                    .iter()
                    .chain(&status.unstaged)
                    .map(|entry| entry.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        json!({ "rules": rules, "present": present })
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(read))
}
