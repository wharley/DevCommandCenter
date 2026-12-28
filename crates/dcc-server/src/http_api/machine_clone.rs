//! `POST /api/v1/machines/:id/tasks/clone`: a project that is only on this
//! computer, cloned on the machine and started there as a task (mockup E1,
//! screen 6: "só neste Mac · clonar na VPS"). The machine's own
//! `POST /api/v1/workspaces/clone` does it in `~/projetos/<folder>`, with
//! this computer's project id so both sides name the same project; the
//! task is listed here like any other the machine runs.
use super::machine_tasks::{created_there, machine_json, machine_json_within, operator};
use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machines/:id/tasks/clone", post(clone))
        .route("/api/v1/machines/:id/tasks/clone/account", post(account))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountInput {
    repository_url: String,
}

/// Who would clone this project there, before the person asks for it
/// (`http_api::code_accounts`, "who-clones").
async fn account(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(machine_id): Path<String>,
    Json(input): Json<AccountInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let repository_url = as_others_reach(input.repository_url).await?;
    machine_json_within(
        &backend,
        &machine_id,
        "POST",
        "/api/v1/machine/code-accounts/who-clones",
        Some(&json!({ "repositoryUrl": repository_url })),
        std::time::Duration::from_secs(120),
    )
    .await
    .map(Json)
    .map_err(HttpApiError::BadGateway)
}

/// The address without the names only this computer's SSH knows.
async fn as_others_reach(repository_url: String) -> Result<String, HttpApiError> {
    tokio::task::spawn_blocking(move || {
        dcc_infra::forge::https_remote::without_ssh_alias(&repository_url)
    })
    .await
    .map_err(|error| HttpApiError::Internal(error.to_string()))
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
    let repository_url = as_others_reach(input.repository_url).await?;
    let body = json!({
        "projectId": input.project_id,
        "repositoryUrl": repository_url,
        "workspaceRoot": workspace_root(folder),
        "baseBranch": input.base_branch,
        "name": null,
        "fromAnotherComputer": true,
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
    created_there(&backend, machine_id, answer).await
}

/// "Clonar" (`POST /api/v1/workspaces/clone`): clones the repository into
/// the folder chosen and starts a task in it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CloneHereInput {
    #[serde(flatten)]
    workspace: dcc_core::application::create_workspace_from_url::CreateWorkspaceFromUrlInput,
    /// The address is the one another computer uses, maybe over its own SSH
    /// key: this machine finds how it reaches the repository.
    #[serde(default)]
    from_another_computer: bool,
}

pub(super) async fn clone_here(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<CloneHereInput>,
) -> Result<Json<Value>, HttpApiError> {
    let mut workspace = input.workspace;
    // A paired desktop clones in this machine's home.
    workspace.workspace_root = expand_home(&workspace.workspace_root);
    let app = desktop_app(&backend)?;
    let mut access = dcc_infra::git_access::GitAccess::default();
    if input.from_another_computer {
        let url = workspace.repository_url.clone();
        let source =
            tokio::task::spawn_blocking(move || dcc_infra::forge::clone_access::resolve(&url))
                .await
                .map_err(|error| HttpApiError::Internal(error.to_string()))?
                .map_err(|refusal| HttpApiError::BadRequest(refusal.to_string()))?;
        workspace.repository_url = source.url;
        access = source.access;
    }
    let output = dcc_tauri::commands::workspace_commands::create_workspace_from_url_with_access(
        &backend.workspace,
        &app,
        workspace,
        access,
    )
    .await
    .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({
        "workspaceId": output.workspace.id,
        "setupReport": output.setup_report,
        "setupHints": output.setup_hints,
    })))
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
