//! `POST /api/v1/skills/checkout`: what the Skills dialog reads of a
//! checkout (its skills, what feeds the agents there and the project's
//! rules), for another DCC whose task lives here.

use super::*;
use dcc_infra::{db::SqliteWorkspaceRepo, workspace_git};

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/skills/checkout", post(checkout))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckoutInput {
    workspace_root: String,
}

async fn checkout(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<CheckoutInput>,
) -> Result<Json<dcc_infra::skills_context::CheckoutSkills>, HttpApiError> {
    let repo = SqliteWorkspaceRepo::open(&backend.workspace.db_path)
        .map_err(|error| HttpApiError::internal(error.to_string()))?;
    let root = input.workspace_root;
    workspace_git::find_workspace_by_root(&repo, &root)
        .await
        .map_err(HttpApiError::internal)?
        .ok_or_else(|| HttpApiError::bad_request("not a task's checkout"))?;
    tokio::task::spawn_blocking(move || dcc_infra::skills_context::read_checkout(&root))
        .await
        .map(Json)
        .map_err(|error| HttpApiError::internal(error.to_string()))
}
