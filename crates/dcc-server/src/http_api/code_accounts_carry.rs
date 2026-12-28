//! "Levar deste Mac" (`docs/mockups/contas-de-codigo.html`, screen 6,
//! local): the accounts signed in here, each with whether it can go, and
//! the ones the person chose sent to the machine, which tries each before
//! keeping it. A token is read when it goes, over the encrypted channel, and
//! is kept nowhere on the way.
//!
//! A login that renews itself does not go: the first renewal on one side
//! signs the other out.

use dcc_infra::forge::code_accounts::{self, CodeAccount, LoginState};
use dcc_infra::forge::{account_sign_in, provider_of_id};

use super::code_accounts::apart;
use super::machine_tasks::{machine_json, operator};
use super::*;

pub(super) fn routes() -> Router<HttpState> {
    Router::new().route(
        "/api/v1/machines/:id/code-accounts/carry",
        get(offered).post(carry),
    )
}

#[derive(Clone, Deserialize, Serialize)]
struct Chosen {
    provider: String,
    host: String,
    login: String,
}

#[derive(Deserialize)]
struct CarryInput {
    accounts: Vec<Chosen>,
}

/// Why an account stays, as the sheet says it.
fn stays(account: &CodeAccount) -> Option<&'static str> {
    match account.state {
        LoginState::Expired => Some("expired"),
        _ if account.renews => Some("renews"),
        _ => None,
    }
}

async fn offered(
    device: Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let accounts = apart(|| Ok(code_accounts::list())).await?;
    let accounts: Vec<Value> = accounts
        .iter()
        .map(|account| {
            let mut row = json!(account);
            row["stays"] = json!(stays(account));
            row
        })
        .collect();
    Ok(Json(json!({ "accounts": accounts })))
}

/// The account in use here goes last: `gh` there, with none before, leaves
/// in use the last one signed in.
fn in_order(chosen: Vec<Chosen>, here: &[CodeAccount]) -> Vec<(Chosen, Option<CodeAccount>)> {
    let mut list: Vec<_> = chosen
        .into_iter()
        .map(|chosen| {
            let account = here
                .iter()
                .find(|account| {
                    account.provider == chosen.provider
                        && account.host == chosen.host
                        && account.login == chosen.login
                })
                .cloned();
            (chosen, account)
        })
        .collect();
    list.sort_by_key(|(_, account)| account.as_ref().is_some_and(|account| account.active));
    list
}

async fn carry(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(machine_id): Path<String>,
    Json(input): Json<CarryInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let here = apart(|| Ok(code_accounts::list())).await?;
    let mut results = Vec::new();
    // One after another: each one changes the same file there.
    for (chosen, account) in in_order(input.accounts, &here) {
        let sent = match &account {
            Some(account) if stays(account).is_none() => send(&backend, &machine_id, &chosen).await,
            Some(_) => Err("Esta conta precisa entrar direto na máquina.".into()),
            None => Err("Esta conta não está mais neste computador.".into()),
        };
        let mut row = json!(chosen);
        row["error"] = json!(sent.err());
        results.push(row);
    }
    Ok(Json(json!({ "accounts": results })))
}

async fn send(backend: &HttpBackend, machine_id: &str, chosen: &Chosen) -> Result<(), String> {
    let forge = provider_of_id(&chosen.provider).ok_or("DCC só entra em GitHub e GitLab.")?;
    let (at, login) = (chosen.host.clone(), chosen.login.clone());
    let token =
        tokio::task::spawn_blocking(move || account_sign_in::token_to_take(forge, &at, &login))
            .await
            .map_err(|error| error.to_string())??;
    let body = json!({ "provider": chosen.provider, "host": chosen.host, "token": token });
    let answer = machine_json(
        backend,
        machine_id,
        "POST",
        "/api/v1/machine/code-accounts/token",
        Some(&body),
    )
    .await?;
    if answer["login"] == chosen.login.as_str() {
        Ok(())
    } else {
        Err("A máquina entrou com outra conta.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(login: &str, active: bool, state: LoginState, renews: bool) -> CodeAccount {
        CodeAccount {
            provider: "github",
            host: "github.com".into(),
            login: login.into(),
            state,
            active,
            renews,
        }
    }

    #[test]
    fn a_login_that_renews_itself_stays() {
        let of = |state, renews| stays(&account("ana", true, state, renews));
        assert_eq!(of(LoginState::Connected, false), None);
        assert_eq!(of(LoginState::Connected, true), Some("renews"));
        assert_eq!(of(LoginState::Expired, true), Some("expired"));
        // Out of reach from here says nothing about the login.
        assert_eq!(of(LoginState::Unreachable, false), None);
    }

    #[test]
    fn the_account_in_use_goes_last_and_an_unknown_one_is_not_sent() {
        let here = [
            account("ana", true, LoginState::Connected, false),
            account("bia", false, LoginState::Connected, false),
        ];
        let chosen = ["ana", "bia", "saiu"].map(|login| Chosen {
            provider: "github".into(),
            host: "github.com".into(),
            login: login.into(),
        });
        let order: Vec<_> = in_order(chosen.into(), &here)
            .into_iter()
            .map(|(chosen, account)| (chosen.login, account.is_some()))
            .collect();
        assert_eq!(
            order,
            [
                ("bia".into(), true),
                ("saiu".into(), false),
                ("ana".into(), true)
            ]
        );
    }
}
