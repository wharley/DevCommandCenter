//! The code accounts of this computer, every host at once ("Contas de
//! código"): who `gh` and `glab` are signed in as, whether each login still
//! works, and whether it can be taken to another computer.

use std::collections::HashMap;

use dcc_core::domain::forge::ForgeCliProvider;
use dcc_core::ports::RepositoryRepo;
use serde::Serialize;
use serde_json::Value;

use crate::db::SqliteWorkspaceRepo;
use crate::forge::{github_cli, gitlab, remote::parse_remote, resolve_cli_binary};
use crate::forge::{provider_id, run_forge_cli_command};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginState {
    Connected,
    /// The forge refused it: the person signs in again.
    Expired,
    /// The host did not answer: nothing is known about the login.
    Unreachable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeAccount {
    pub provider: &'static str,
    pub host: String,
    /// Empty when only the host is known (an old GitLab login).
    pub login: String,
    pub state: LoginState,
    /// The one its CLI uses when nothing says which.
    pub active: bool,
    /// The login renews itself: using it on two computers, one renewal
    /// signs the other out.
    pub renews: bool,
}

/// Every account signed in here. A CLI that is not installed has none.
pub fn list() -> Vec<CodeAccount> {
    std::thread::scope(|scope| {
        let gitlab = scope.spawn(gitlab_accounts);
        let mut accounts = github_accounts();
        accounts.extend(gitlab.join().unwrap_or_default());
        accounts
    })
}

fn github_accounts() -> Vec<CodeAccount> {
    let answer = resolve_cli_binary("gh").and_then(|gh| github_cli::auth_status(&gh, None));
    answer
        .ok()
        .and_then(|answer| serde_json::from_str::<Value>(&answer.hosts).ok())
        .map(|said| github_said(&said))
        .unwrap_or_default()
}

/// Out of `gh auth status --json hosts`.
fn github_said(said: &Value) -> Vec<CodeAccount> {
    let mut accounts: Vec<CodeAccount> = said["hosts"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(host, entries)| {
            entries
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let login = entry["login"].as_str().map(str::trim)?;
                    (!login.is_empty()).then(|| CodeAccount {
                        provider: provider_id(ForgeCliProvider::Github),
                        host: host.clone(),
                        login: login.to_string(),
                        state: match entry["state"].as_str() {
                            None | Some("success") => LoginState::Connected,
                            Some("timeout") => LoginState::Unreachable,
                            Some(_) => LoginState::Expired,
                        },
                        active: entry["active"].as_bool().unwrap_or(false),
                        renews: entry["refreshable"].as_bool().unwrap_or(false),
                    })
                })
        })
        .collect();
    accounts.sort_by(|a, b| (&a.host, &a.login).cmp(&(&b.host, &b.login)));
    accounts
}

fn gitlab_accounts() -> Vec<CodeAccount> {
    let Ok((_, said)) = gitlab::status_of_every_host() else {
        return Vec::new();
    };
    let mut accounts = gitlab_said(&said);
    for account in &mut accounts {
        if account.login.is_empty() {
            account.login = glab_config(&account.host, "user").unwrap_or_default();
        }
        account.renews = glab_config(&account.host, "is_oauth2").as_deref() == Some("true");
    }
    accounts
}

fn glab_config(host: &str, key: &str) -> Option<String> {
    let glab = resolve_cli_binary("glab").ok()?;
    let output = run_forge_cli_command(&glab, |command| {
        command.args(["config", "get", key, "--host", host]);
    })
    .ok()?;
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !value.is_empty()).then_some(value)
}

/// Out of `glab auth status`: each host on a line of its own, what is known
/// about it indented below. A host without a token was signed out.
fn gitlab_said(text: &str) -> Vec<CodeAccount> {
    let mut accounts: Vec<CodeAccount> = Vec::new();
    let mut has_token = true;
    for line in text.lines() {
        let words = line.trim();
        let is_host = !words.is_empty()
            && !line.starts_with(char::is_whitespace)
            && !words.contains(char::is_whitespace)
            && words.contains(['.', ':']);
        if is_host {
            if !has_token {
                accounts.pop();
            }
            has_token = false;
            accounts.push(CodeAccount {
                provider: provider_id(ForgeCliProvider::Gitlab),
                host: words.to_string(),
                login: String::new(),
                state: LoginState::Expired,
                active: true,
                renews: false,
            });
            continue;
        }
        let Some(account) = accounts.last_mut() else {
            continue;
        };
        if let Some((_, rest)) = words.split_once("Logged in to ") {
            if let Some((_, login)) = rest.split_once(" as ") {
                account.login = login
                    .split(|c: char| c.is_whitespace() || c == '(')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                account.state = LoginState::Connected;
                has_token = true;
            }
        } else if words.contains("API call failed") {
            if no_answer(words) {
                account.state = LoginState::Unreachable;
            }
        } else if words.contains("Token found") {
            has_token = true;
        }
    }
    if !has_token {
        accounts.pop();
    }
    accounts
}

/// The words of Go's network errors: the host never answered.
fn no_answer(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    [
        "dial tcp",
        "no such host",
        "connection refused",
        "connection reset",
        "deadline exceeded",
        "i/o timeout",
        "tls handshake timeout",
        "network is unreachable",
    ]
    .iter()
    .any(|words| said.contains(words))
}

/// How many projects of this computer use each account: (host, login).
pub fn projects(repo: &SqliteWorkspaceRepo) -> HashMap<(String, String), usize> {
    let mut used = HashMap::new();
    for bound in repo.list_forge_bound_repositories().unwrap_or_default() {
        let repository = futures::executor::block_on(repo.get_repository(&bound.id));
        let host = repository
            .ok()
            .flatten()
            .and_then(|repository| parse_remote(repository.remote_url.as_deref()?))
            .map(|remote| remote.host);
        if let Some(host) = host {
            *used.entry((host, bound.login)).or_default() += 1;
        }
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_github_account_says_how_its_login_is() {
        let accounts = github_said(&json!({ "hosts": {
            "github.com": [
                { "state": "success", "login": "bia", "active": true, "refreshable": true },
                { "state": "error", "login": "ana", "active": false },
            ],
            "ghe.acme.com": [{ "state": "timeout", "login": "ana", "active": true }],
        }}));
        let told: Vec<_> = accounts
            .iter()
            .map(|a| (a.host.as_str(), a.login.as_str(), a.state, a.renews))
            .collect();
        assert_eq!(
            told,
            [
                ("ghe.acme.com", "ana", LoginState::Unreachable, false),
                ("github.com", "ana", LoginState::Expired, false),
                ("github.com", "bia", LoginState::Connected, true),
            ]
        );
    }

    // As glab 1.95 and 1.141 write it (hosts and names changed).
    const GLAB: &str = "gitlab.com
  x gitlab.com: API call failed: oauth2: \"invalid_grant\" \"The grant is invalid\"
  ✓ Git operations for gitlab.com configured to use https protocol.
  ✓ REST API Endpoint: https://gitlab.com/api/v4/
  ✓ Token found: **************************
gitlab.acme.com
  ✓ Logged in to gitlab.acme.com as ana.souza (/home/ana/.config/glab-cli/config.yml)
  ✓ Token found in config file: **************************
gitlab.longe.com
  x gitlab.longe.com: API call failed: Get \"https://gitlab.longe.com/api/v4/user\": dial tcp 10.0.0.1:443: i/o timeout
  ✓ Token found in keyring: **************************
gitlab.saiu.com
  x gitlab.saiu.com: API call failed: 401 Unauthorized
  ! No token found (checked config file, keyring, and environment variables).

  X could not authenticate to one or more of the configured GitLab instances..
";

    #[test]
    fn one_host_signed_out_does_not_hide_the_others() {
        let told: Vec<_> = gitlab_said(GLAB)
            .into_iter()
            .map(|a| (a.host, a.login, a.state))
            .collect();
        assert_eq!(
            told,
            [
                ("gitlab.com".into(), String::new(), LoginState::Expired),
                (
                    "gitlab.acme.com".into(),
                    "ana.souza".into(),
                    LoginState::Connected
                ),
                (
                    "gitlab.longe.com".into(),
                    String::new(),
                    LoginState::Unreachable
                ),
            ]
        );
    }

    #[test]
    fn a_glab_without_hosts_has_no_account() {
        assert!(gitlab_said(
            "no GitLab instances have been authenticated with glab; run `glab auth login` to authenticate"
        )
        .is_empty());
    }

    /// Reads only, and prints no token: the accounts of this computer and,
    /// for `DCC_LIVE_HOSTS` (comma separated), what each host is.
    #[test]
    #[ignore = "reads the accounts signed in on this computer"]
    fn live_accounts_and_hosts_are_told() {
        for account in list() {
            println!("{account:?}");
        }
        for host in std::env::var("DCC_LIVE_HOSTS")
            .unwrap_or_default()
            .split(',')
        {
            println!("{:?}", crate::forge::account_sign_in::check(host));
        }
    }
}
