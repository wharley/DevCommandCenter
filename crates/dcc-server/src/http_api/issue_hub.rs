//! The hub's "Issues" over HTTP (A2): the open issues of the projects, one
//! issue's detail, and tying a task just created to its issue. The relay
//! never forwards `/api/v1/issue-hub/`.
use super::*;
use dcc_core::domain::issue_task::IssueDetail;
use dcc_tauri::commands::issue_hub::{self, IssueHubDetailInput};

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/issue-hub/list", post(list))
        .route("/api/v1/issue-hub/detail", post(detail))
        .route("/api/v1/issue-hub/link", post(link))
}

fn reply<T: serde::Serialize>(result: Result<T, String>) -> Result<Json<Value>, HttpApiError> {
    result
        .map(|output| Json(json!(output)))
        .map_err(HttpApiError::bad_request)
}

async fn list(State(backend): State<Arc<HttpBackend>>) -> Result<Json<Value>, HttpApiError> {
    reply(issue_hub::issue_hub_list_with_state(&backend.workspace).await)
}

async fn detail(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<IssueHubDetailInput>,
) -> Result<Json<Value>, HttpApiError> {
    pull_request_hub::known_repository(&backend, &input.repository_root).await?;
    reply(issue_hub::issue_hub_detail_with_state(&backend.workspace, input).await)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkBody {
    workspace_id: String,
    issue: IssueDetail,
}

/// The task the app just created from the issue, tied to it.
async fn link(
    State(backend): State<Arc<HttpBackend>>,
    Json(body): Json<LinkBody>,
) -> Result<Json<Value>, HttpApiError> {
    reply(
        issue_hub::link_task_issue_with_state(&backend.workspace, &body.workspace_id, &body.issue)
            .map(|()| json!({ "ok": true })),
    )
}
