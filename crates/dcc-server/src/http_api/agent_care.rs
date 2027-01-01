//! What a paired desktop needs to look after the agents that live here, as
//! this computer's own screen does: a change to what wakes one, and what the
//! form picks from — the skills and the folders of each project here.

use super::*;
use dcc_core::domain::agent_suggestions::ProjectFolders;
use dcc_core::ports::RepositoryRepo;
use dcc_tauri::agent_triggers::TriggerChange;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/agents/form", get(form))
        .route("/api/v1/agents/:agent_id/triggers", post(change_triggers))
        .route("/api/v1/agents/reviews/looked", post(looked))
}

async fn change_triggers(
    State(backend): State<Arc<HttpBackend>>,
    Path(agent_id): Path<String>,
    Json(change): Json<TriggerChange>,
) -> Result<Json<Value>, HttpApiError> {
    let id = agent_id.trim().to_string();
    backend
        .sessions
        .resident_agent(&id)
        .map_err(|error| HttpApiError::bad_request(error.to_string()))?
        .ok_or_else(|| HttpApiError::not_found("agent not found"))?;
    agent_clock::with_triggers(&backend, |triggers| triggers.apply(&id, change))
        .ok_or_else(|| HttpApiError::internal("the triggers cannot be written".to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct Looked {
    url: String,
    /// The person sent it, or it failed and they saw why: nothing waits.
    #[serde(default)]
    settled: bool,
}

/// The person has been on a review this computer ran by itself.
async fn looked(
    State(backend): State<Arc<HttpBackend>>,
    Json(looked): Json<Looked>,
) -> Result<Json<Value>, HttpApiError> {
    if let Some(state) = backend.unattended.get() {
        state.looked(&looked.url, looked.settled);
    }
    Ok(Json(json!({ "ok": true })))
}

/// A project here, as the form offers it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FormProject {
    project_id: String,
    folders: ProjectFolders,
    /// Name and description.
    skills: Vec<(String, String)>,
}

async fn form(State(config): State<Arc<RwLock<HttpConfig>>>) -> Result<Json<Value>, HttpApiError> {
    let db_path = config.read().await.db_path.clone();
    let projects = tokio::task::spawn_blocking(move || {
        let repo = dcc_infra::db::SqliteWorkspaceRepo::open(&db_path)?;
        let projects = futures::executor::block_on(repo.list_repositories())?
            .into_iter()
            .filter(|repository| {
                dcc_core::domain::no_project::is_persons_project(&repository.project_id.0)
            })
            .map(|repository| FormProject {
                folders: dcc_infra::project_folders::scan_folders(std::path::Path::new(
                    &repository.root_path,
                )),
                skills: dcc_infra::skills::project_skills(&repository.root_path),
                project_id: repository.project_id.0,
            })
            .collect::<Vec<_>>();
        Ok::<_, dcc_core::CoreError>(projects)
    })
    .await
    .map_err(|error| HttpApiError::internal(error.to_string()))?
    .map_err(|error| HttpApiError::internal(error.to_string()))?;
    Ok(Json(json!({ "projects": projects })))
}

#[cfg(test)]
mod tests {
    use crate::pairing::ClientKind;
    use crate::remote_connector::path_allowed_for;

    #[test]
    fn only_the_paired_desktop_looks_after_the_agents_here() {
        for route in [
            "/api/v1/agents",
            "/api/v1/agents/form",
            "/api/v1/agents/dev",
            "/api/v1/agents/dev/delete",
            "/api/v1/agents/dev/triggers",
            "/api/v1/agents/reviews/looked",
            "/api/v1/agents/dev/memory",
            "/api/v1/agent-changes/c-1/accept",
        ] {
            assert!(path_allowed_for(route, ClientKind::Desktop), "{route}");
            assert!(!path_allowed_for(route, ClientKind::Phone), "{route}");
        }
    }
}
