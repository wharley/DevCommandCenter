//! The project's team decisions (`.devcommandcenter/decisions/`) put in its
//! memory as pages, so a prompt about their subject brings them back. The plugin's
//! `SessionStart` asks for it every time and `dcc_decision_add` after
//! writing one; the same decisions are written once per run of the backend.

use super::*;
use dcc_infra::ai_memory::AiMemoryConfig;
use dcc_infra::project_decisions::remember_decisions;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DecisionsInput {
    project_id: String,
    /// The folder the decisions are read from.
    checkout: String,
}

pub(super) async fn remember(
    Json(input): Json<DecisionsInput>,
) -> Result<Json<Value>, HttpApiError> {
    let project_id = input.project_id.trim().to_string();
    let checkout = input.checkout.trim().to_string();
    if project_id.is_empty() || !FsPath::new(&checkout).is_absolute() {
        return Err(HttpApiError::bad_request(
            "projectId and an absolute checkout are required",
        ));
    }
    let config = AiMemoryConfig::from_env_for_project(&project_id).ok_or_else(|| {
        HttpApiError::service_unavailable("DCC's memory (ai-memory) is not running")
    })?;
    let kept = remember_decisions(config, &checkout, &record_dir())
        .await
        .map_err(HttpApiError::service_unavailable)?;
    Ok(Json(json!({ "kept": kept })))
}

/// Where the backend keeps which decision pages it wrote per project, the
/// same folder the DCC app's turns use.
fn record_dir() -> PathBuf {
    crate::daemon_client::default_app_data_dir().join("decision-pages")
}
