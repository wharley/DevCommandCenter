//! "Contas de código" of this machine (`dcc_infra::forge::code_accounts`):
//! who is signed in to each code host and how many projects use them, what
//! a host is before anyone signs in to it, a token pasted or brought from
//! the person's other computer, and leaving one account. The one-time code
//! goes through `machine_sign_in`. It also says which account would clone a
//! project another computer names. The operator and a paired desktop only
//! (`remote_connector::path_allowed_for`).

use dcc_core::domain::forge::ForgeCliProvider;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::forge::{account_sign_in, clone_access, code_accounts, provider_id, provider_of_id};
use dcc_tauri::state::WorkspaceCommandState;

use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machine/code-accounts", get(list))
        .route("/api/v1/machine/code-accounts/check", post(check))
        .route("/api/v1/machine/code-accounts/token", post(token))
        .route("/api/v1/machine/code-accounts/sign-out", post(sign_out))
        .route("/api/v1/machine/code-accounts/who-clones", post(who_clones))
}

#[derive(Deserialize)]
struct CheckInput {
    host: String,
}

/// Never logged nor shown: no `Debug`.
#[derive(Deserialize)]
struct TokenInput {
    provider: String,
    host: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WhoClonesInput {
    repository_url: String,
}

#[derive(Deserialize)]
struct SignOutInput {
    provider: String,
    host: String,
    login: String,
}

pub(super) fn host(typed: &str) -> Result<String, HttpApiError> {
    account_sign_in::host_of(typed)
        .ok_or_else(|| HttpApiError::bad_request("Este endereço não parece de um servidor."))
}

pub(super) fn provider(id: &str) -> Result<ForgeCliProvider, HttpApiError> {
    provider_of_id(id).ok_or_else(|| HttpApiError::bad_request("DCC só entra em GitHub e GitLab."))
}

/// The CLIs answer in their own time, off the server's threads.
pub(super) async fn apart<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, HttpApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| HttpApiError::internal(error.to_string()))?
        .map_err(HttpApiError::bad_request)
}

/// The projects without an account that works get the one that has access.
pub(super) fn bind_projects(workspace: &WorkspaceCommandState) {
    let bound =
        dcc_tauri::commands::forge_commands::workspace_backfill_forge_repo_bindings_with_state(
            workspace,
        );
    if let Err(error) = bound {
        eprintln!("[code-accounts] projects were not bound: {error}");
    }
}

async fn list(State(backend): State<Arc<HttpBackend>>) -> Result<Json<Value>, HttpApiError> {
    let db_path = backend.workspace.db_path.clone();
    let (accounts, hosts) = apart(move || {
        let repo = SqliteWorkspaceRepo::open(&db_path).map_err(|error| error.to_string())?;
        let used = code_accounts::projects(&repo);
        let list = code_accounts::list();
        let hosts = code_accounts::hosts(&repo, &list);
        let accounts = list
            .into_iter()
            .map(|account| {
                let projects = used.get(&(account.host.clone(), account.login.clone()));
                let mut row = json!(account);
                row["projects"] = json!(projects.copied().unwrap_or(0));
                row
            })
            .collect::<Vec<_>>();
        Ok((accounts, hosts))
    })
    .await?;
    Ok(Json(json!({ "accounts": accounts, "hosts": hosts })))
}

async fn who_clones(Json(input): Json<WhoClonesInput>) -> Result<Json<Value>, HttpApiError> {
    let answer = apart(move || Ok(clone_access::resolve(&input.repository_url))).await?;
    Ok(Json(said(answer.map(|source| source.login))))
}

fn said(answer: Result<Option<String>, clone_access::Refusal>) -> Value {
    match answer {
        Ok(login) => json!({ "clones": true, "login": login }),
        Err(refusal) => json!({
            "clones": false,
            "provider": refusal.provider.map(provider_id),
            "host": refusal.host,
            "logins": refusal.logins,
            "reaches": refusal.reaches,
        }),
    }
}

async fn check(Json(input): Json<CheckInput>) -> Result<Json<Value>, HttpApiError> {
    let host = host(&input.host)?;
    apart(move || Ok(Json(json!(account_sign_in::check(&host))))).await
}

async fn token(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<TokenInput>,
) -> Result<Json<Value>, HttpApiError> {
    let (provider, host) = (provider(&input.provider)?, host(&input.host)?);
    let program = match provider {
        ForgeCliProvider::Github => "gh",
        ForgeCliProvider::Gitlab => "glab",
    };
    crate::code_programs::ensure(program)
        .await
        .map_err(HttpApiError::bad_request)?;
    let workspace = backend.workspace.clone();
    let login = apart(move || {
        let login = account_sign_in::enter_with_token(provider, &host, &input.token)?;
        bind_projects(&workspace);
        Ok(login)
    })
    .await?;
    Ok(Json(json!({ "login": login })))
}

async fn sign_out(
    State(backend): State<Arc<HttpBackend>>,
    Json(input): Json<SignOutInput>,
) -> Result<Json<Value>, HttpApiError> {
    let (provider, host) = (provider(&input.provider)?, host(&input.host)?);
    let workspace = backend.workspace.clone();
    apart(move || {
        account_sign_in::sign_out(provider, &host, input.login.trim())?;
        // Its projects go to another account that has access, or to none.
        bind_projects(&workspace);
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_clones_says_the_account_or_what_is_missing() {
        assert_eq!(
            said(Ok(Some("ana".into()))),
            json!({ "clones": true, "login": "ana" })
        );
        let refusal = clone_access::Refusal {
            host: "github.com".into(),
            provider: Some(ForgeCliProvider::Github),
            repository: "acme/app".into(),
            logins: vec!["ana".into()],
            reaches: true,
        };
        assert_eq!(
            said(Err(refusal)),
            json!({ "clones": false, "provider": "github", "host": "github.com",
                "logins": ["ana"], "reaches": true })
        );
    }

    #[test]
    fn only_a_code_host_is_signed_in_to() {
        assert!(provider("github").is_ok() && provider("gitlab").is_ok());
        assert!(provider("bitbucket").is_err());
        assert_eq!(
            host("https://gitlab.acme.com/").ok().as_deref(),
            Some("gitlab.acme.com")
        );
        assert!(host("não é endereço").is_err());
    }
}
