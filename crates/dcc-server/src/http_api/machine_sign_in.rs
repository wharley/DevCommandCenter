//! `/api/v1/machine/sign-in` (`crate::machine_sign_in`): the paired
//! desktop's "Entrar" for this machine's CLIs and GitHub. It starts the
//! login here, reads how it is going, passes a pasted code and cancels.
//! `GET /api/v1/machine/github` says who `gh` is signed in as here.

use super::*;
use crate::machine_sign_in;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machine/sign-in", post(start))
        .route("/api/v1/machine/sign-in/:flow_id", get(read))
        .route("/api/v1/machine/sign-in/:flow_id/code", post(code))
        .route("/api/v1/machine/sign-in/:flow_id/cancel", post(cancel))
        .route("/api/v1/machine/github", get(github))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartInput {
    provider_id: String,
    #[serde(default)]
    account_id: Option<String>,
    /// The code host; an app before several hosts names none.
    #[serde(default)]
    host: Option<String>,
}

#[derive(Deserialize)]
struct CodeInput {
    code: String,
}

async fn start(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<StartInput>,
) -> Result<Json<Value>, HttpApiError> {
    let provider = input.provider_id.trim();
    let account = input.account_id.filter(|id| !id.trim().is_empty());
    // One of the commands kept on here signs in to AWS (`crate::always_on`).
    if let ("aws", Some(item)) = (provider, &account) {
        return super::always_on::keeper()?
            .sign_in(item)
            .map(|flow| Json(json!(flow)))
            .map_err(HttpApiError::bad_request);
    }
    if let Some(forge) = dcc_infra::forge::provider_of_id(provider) {
        let host = match input.host.as_deref() {
            Some(host) => super::code_accounts::host(host)?,
            None if provider == "github" => "github.com".into(),
            None => "gitlab.com".into(),
        };
        let workspace = backend.workspace.clone();
        return machine_sign_in::shared()
            .start_forge(forge, &host, move || {
                super::code_accounts::bind_projects(&workspace)
            })
            .map(|flow| Json(json!(flow)))
            .map_err(HttpApiError::bad_request);
    }
    let env = match &account {
        Some(account_id) => {
            let account = backend
                .sessions
                .list_provider_accounts()
                .map_err(|error| HttpApiError::bad_request(error.to_string()))?
                .into_iter()
                .find(|account| &account.id == account_id && account.provider_id.0 == provider)
                .ok_or_else(|| HttpApiError::bad_request("Essa conta não existe nesta máquina."))?;
            dcc_providers::account_login_env(provider, &account.config_dir)
                .map_err(|error| HttpApiError::bad_request(error.to_string()))?
        }
        None => Vec::new(),
    };
    let flow = machine_sign_in::shared()
        .start(provider, account, env)
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!(flow)))
}

async fn read(Path(flow_id): Path<String>) -> Result<Json<Value>, HttpApiError> {
    machine_sign_in::shared()
        .get(&flow_id)
        .map(|flow| Json(json!(flow)))
        .ok_or_else(|| HttpApiError::not_found("Este login já acabou."))
}

async fn code(
    Path(flow_id): Path<String>,
    Json(input): Json<CodeInput>,
) -> Result<Json<Value>, HttpApiError> {
    machine_sign_in::shared()
        .submit_code(&flow_id, &input.code)
        .map(|flow| Json(json!(flow)))
        .map_err(HttpApiError::bad_request)
}

async fn cancel(Path(flow_id): Path<String>) -> Json<Value> {
    machine_sign_in::shared().cancel(&flow_id);
    Json(json!({ "ok": true }))
}

async fn github() -> Json<Value> {
    Json(json!(machine_sign_in::github().await))
}
