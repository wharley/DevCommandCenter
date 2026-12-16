//! `POST /api/v1/machines/:id/tasks/clone`: a project that is only on this
//! computer, cloned on the machine and started there as a task (mockup E1,
//! screen 6: "só neste Mac · clonar na VPS"). The machine's own
//! `POST /api/v1/workspaces/clone` does it in `~/projetos/<folder>`, with
//! this computer's project id so both sides name the same project; the
//! task is mirrored here like any other the machine runs.
use super::machine_tasks::{machine_json, machine_json_within, mirror_created, operator};
use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route("/api/v1/machines/:id/tasks/clone", post(clone))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CloneInput {
    project_id: String,
    repository_url: String,
    #[serde(default)]
    base_branch: String,
    /// The folder under `~/projetos` on the machine.
    folder: String,
}

/// A folder name as it goes in a path: nothing that climbs or nests.
fn folder(value: &str) -> Option<&str> {
    let plain = !value.is_empty()
        && !value.starts_with('.')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    plain.then_some(value)
}

/// The machine's place for it, which its DCC opens from its home.
fn workspace_root(folder: &str) -> String {
    format!("~/projetos/{folder}")
}

async fn clone(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(machine_id): Path<String>,
    Json(input): Json<CloneInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let folder = folder(&input.folder)
        .ok_or_else(|| HttpApiError::BadRequest("unexpected folder".into()))?;
    // An older DCC there would take "~" as a folder: it answers its health
    // only from the version that opens it from its home.
    if machine_json(&backend, &machine_id, "GET", "/api/v1/machine/health", None)
        .await
        .is_err()
    {
        return Err(HttpApiError::BadGateway(
            "O DCC da máquina ainda não clona projetos daqui. Atualize o DCC lá.".into(),
        ));
    }
    let body = json!({
        "projectId": input.project_id,
        "repositoryUrl": input.repository_url,
        "workspaceRoot": workspace_root(folder),
        "baseBranch": input.base_branch,
        "name": null,
    });
    // A first clone of a big repository takes minutes.
    let answer = machine_json_within(
        &backend,
        &machine_id,
        "POST",
        "/api/v1/workspaces/clone",
        Some(&body),
        std::time::Duration::from_secs(900),
    )
    .await
    .map_err(HttpApiError::BadGateway)?;
    mirror_created(&backend, machine_id, answer).await
}

/// `~/x` on the machine that clones it: its own home.
pub(super) fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::Path::new(&home)
            .join(rest)
            .to_string_lossy()
            .into_owned(),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_never_climbs_out_of_projetos() {
        assert_eq!(folder("crm-lme.interface"), Some("crm-lme.interface"));
        assert_eq!(folder("../etc"), None);
        assert_eq!(folder("a/b"), None);
        assert_eq!(folder(".ssh"), None);
        assert_eq!(folder(""), None);
        assert_eq!(workspace_root("app"), "~/projetos/app");
    }

    #[test]
    fn only_a_path_from_home_is_expanded() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(
            expand_home("~/projetos/app"),
            format!("{home}/projetos/app")
        );
        assert_eq!(expand_home("/srv/app"), "/srv/app");
        assert_eq!(expand_home("~other/app"), "~other/app");
    }
}
