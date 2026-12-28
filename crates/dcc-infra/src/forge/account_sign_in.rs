//! Signing this computer in to a code host and out of it. What is asked of
//! the person depends on the host: a one-time code (`machine_sign_in` runs
//! it), or a token for a GitLab of their own, whose built-in application
//! only exists since GitLab 19.7.
//!
//! A token is typed into `gh`/`glab`, never put in a command line, and is
//! tried before it is kept: one that fails replaces nothing.

use std::time::Duration;

use dcc_core::domain::forge::ForgeCliProvider;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde::Serialize;
use serde_json::Value;

use crate::forge::accounts::backend_for;
use crate::forge::code_accounts::{self, LoginState};
use crate::forge::{
    detect, github, gitlab, provider_id, resolve_cli_binary, run_forge_cli_command,
};
use crate::process::{run_command_with_input, run_command_with_timeout};

const TIMEOUT: Duration = Duration::from_secs(45);

/// How the person signs in to a host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    Code,
    Token,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCheck {
    pub host: String,
    /// This computer reaches it.
    pub reaches: bool,
    /// `None`: it answers, and is neither GitHub nor GitLab.
    pub provider: Option<&'static str>,
    pub way: Option<Way>,
    /// Where a token is made, its permissions already marked.
    pub token_page: Option<String>,
}

/// A host as the person may write it: an address, or with `https://`.
pub fn host_of(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let host = typed
        .strip_prefix("https://")
        .or_else(|| typed.strip_prefix("http://"))
        .unwrap_or(typed)
        .split('/')
        .next()?
        .to_ascii_lowercase();
    let plain = host.contains('.')
        && !host.starts_with(['-', '.'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    plain.then_some(host)
}

/// Before anything is asked of the person: does this computer reach the
/// host, and what is it.
pub fn check(host: &str) -> HostCheck {
    let provider = detect::provider_of_host(host);
    let way = provider.map(|provider| way(provider, host));
    HostCheck {
        host: host.to_string(),
        reaches: crate::forge::clone_access::reaches(host),
        provider: provider.map(provider_id),
        way,
        token_page: (way == Some(Way::Token)).then(|| token_page(host)),
    }
}

pub fn way(provider: ForgeCliProvider, host: &str) -> Way {
    match provider {
        ForgeCliProvider::Gitlab if host != "gitlab.com" => Way::Token,
        _ => Way::Code,
    }
}

/// GitLab takes the name and the scopes of the token from the address (this
/// one since 18.9).
fn token_page(host: &str) -> String {
    format!("https://{host}/-/user_settings/personal_access_tokens/legacy/new?name=DCC&scopes=api,write_repository")
}

/// Signs in with a token and answers whose it is.
pub fn enter_with_token(
    provider: ForgeCliProvider,
    host: &str,
    token: &str,
) -> Result<String, String> {
    let token = token.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err("Cole o token inteiro, sem espaços.".into());
    }
    if !crate::forge::clone_access::reaches(host) {
        return Err(unreachable(host));
    }
    let before = active_login(provider, host);
    let login = match provider {
        ForgeCliProvider::Github => {
            let login = github_login_of(host, token)?;
            keep(
                "gh",
                &["auth", "login", "-h", host, "-p", "https", "--with-token"],
                token,
            )?;
            login
        }
        ForgeCliProvider::Gitlab => {
            let login = gitlab_login_of(host, token)?;
            keep(
                "glab",
                &[
                    "auth",
                    "login",
                    "--hostname",
                    host,
                    "--git-protocol",
                    "https",
                    "--api-protocol",
                    "https",
                    "--stdin",
                ],
                token,
            )?;
            login
        }
    };
    settle(provider, host, before.as_deref())?;
    let kept = backend_for(provider).list_logins(host, true)?;
    if !kept.contains(&login) {
        return Err(format!(
            "{host} aceitou o token, mas a conta {login} não ficou guardada nesta máquina."
        ));
    }
    Ok(login)
}

pub fn unreachable(host: &str) -> String {
    format!("Esta máquina não alcança {host}. Pode ser VPN, túnel ou bloqueio de rede.")
}

fn keep(program: &str, args: &[&str], token: &str) -> Result<(), String> {
    let cli = resolve_cli_binary(program)?;
    let output = run_command_with_input(
        &cli,
        |command| {
            command.args(args);
        },
        token,
        TIMEOUT,
    )?;
    if output.status.success() {
        return Ok(());
    }
    // Nothing these print repeats the token; it is taken out all the same.
    let said = String::from_utf8_lossy(&output.stderr).replace(token, "•••");
    Err(said.trim().to_string())
}

/// The account a token belongs to, asked before `gh` keeps anything.
fn github_login_of(host: &str, token: &str) -> Result<String, String> {
    let gh = resolve_cli_binary("gh")?;
    let output = run_command_with_timeout(
        &gh,
        |command| {
            command.args(["api", "--hostname", host, "user", "--jq", ".login"]);
            for name in ["GH_TOKEN", "GH_ENTERPRISE_TOKEN"] {
                command.env(name, token);
            }
        },
        TIMEOUT,
    )?;
    let login = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() && !login.is_empty() {
        return Ok(login);
    }
    let said = String::from_utf8_lossy(&output.stderr).replace(token, "•••");
    Err(if said.contains("401") {
        refused(host)
    } else {
        said.trim().to_string()
    })
}

fn refused(host: &str) -> String {
    format!("{host} não aceitou este token. Ele pode ter vencido ou sido revogado.")
}

/// The same for GitLab, which also says what the token may do.
fn gitlab_login_of(host: &str, token: &str) -> Result<String, String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        // A token never follows a redirect to another address.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    let ask = |path: &str| {
        client
            .get(format!("https://{host}/api/v4/{path}"))
            .header("PRIVATE-TOKEN", token)
            .send()
            .map_err(|error| error.without_url().to_string())
    };
    let user = ask("user")?;
    let status = user.status();
    let user: Value = user.json().unwrap_or_default();
    let login = gitlab_user(host, status, &user)?;
    // An older GitLab does not answer this; then nothing is known.
    if let Ok(answer) = ask("personal_access_tokens/self") {
        if answer.status().is_success() {
            if let Some(missing) = missing_scope(&answer.json().unwrap_or_default()) {
                return Err(format!(
                    "Falta a permissão {missing} neste token. Crie outro com ela marcada."
                ));
            }
        }
    }
    Ok(login)
}

fn gitlab_user(host: &str, status: StatusCode, user: &Value) -> Result<String, String> {
    match user["username"].as_str() {
        Some(login) if status.is_success() => Ok(login.to_string()),
        _ if status == StatusCode::UNAUTHORIZED => Err(refused(host)),
        _ if status == StatusCode::FORBIDDEN => {
            Err("Falta a permissão api neste token. Crie outro com ela marcada.".into())
        }
        _ => Err(format!("{host} respondeu {status}.")),
    }
}

/// `api` also lets git read and write over HTTPS.
fn missing_scope(token: &Value) -> Option<&'static str> {
    let scopes = token["scopes"].as_array()?;
    (!scopes.iter().any(|scope| scope == "api")).then_some("api")
}

/// The account the host's CLI uses today, while it works.
pub fn active_login(provider: ForgeCliProvider, host: &str) -> Option<String> {
    code_accounts::list()
        .into_iter()
        .find(|account| {
            account.provider == provider_id(provider)
                && account.host == host
                && account.active
                && account.state == LoginState::Connected
        })
        .map(|account| account.login)
}

/// After a sign-in: git uses the login over HTTPS, and the account that was
/// in use before stays the one in use (`gh` changes it to the newest).
pub fn settle(provider: ForgeCliProvider, host: &str, before: Option<&str>) -> Result<(), String> {
    if let (ForgeCliProvider::Github, Some(before)) = (provider, before) {
        let gh = resolve_cli_binary("gh")?;
        run_forge_cli_command(&gh, |command| {
            command.args(["auth", "switch", "-h", host, "-u", before]);
        })?;
    }
    set_git_helper(provider, host)?;
    forget(provider, host);
    Ok(())
}

/// What was read about the host before is read again.
fn forget(provider: ForgeCliProvider, host: &str) {
    let backend = backend_for(provider);
    let _ = backend.auth_status(host, true);
    let _ = backend.list_hosts(true);
}

/// `git push` over HTTPS asks the CLI for the login, unless git already has
/// who to ask for this host (the Mac's Keychain, or one the person set).
fn set_git_helper(provider: ForgeCliProvider, host: &str) -> Result<(), String> {
    let git = |args: &[&str]| {
        run_forge_cli_command(std::path::Path::new("git"), |command| {
            command.args(args);
        })
    };
    let address = format!("https://{host}");
    let known = git(&["config", "--get-urlmatch", "credential.helper", &address])?;
    if !String::from_utf8_lossy(&known.stdout).trim().is_empty() {
        return Ok(());
    }
    if provider == ForgeCliProvider::Github {
        let gh = resolve_cli_binary("gh")?;
        let set = run_forge_cli_command(&gh, |command| {
            command.args(["auth", "setup-git", "-h", host]);
        })?;
        return done(&set);
    }
    let glab = resolve_cli_binary("glab")?;
    let key = format!("credential.{address}.helper");
    let helper = format!("!'{}' auth git-credential", glab.display());
    done(&git(&["config", "--global", "--replace-all", &key, ""])?)?;
    done(&git(&["config", "--global", "--add", &key, &helper])?)
}

fn done(output: &std::process::Output) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// Signs one account out of this computer; nothing changes on the forge.
pub fn sign_out(provider: ForgeCliProvider, host: &str, login: &str) -> Result<(), String> {
    let output = match provider {
        ForgeCliProvider::Github => {
            let gh = resolve_cli_binary("gh")?;
            run_forge_cli_command(&gh, |command| {
                command.args(["auth", "logout", "-h", host, "-u", login]);
            })?
        }
        ForgeCliProvider::Gitlab => {
            let glab = resolve_cli_binary("glab")?;
            run_forge_cli_command(&glab, |command| {
                command.args(["auth", "logout", "--hostname", host]);
            })?
        }
    };
    done(&output)?;
    forget(provider, host);
    Ok(())
}

/// The token of an account signed in here, to take it to another computer
/// of the same person.
pub fn token_to_take(
    provider: ForgeCliProvider,
    host: &str,
    login: &str,
) -> Result<String, String> {
    match provider {
        ForgeCliProvider::Github => github::stored_token(host, login),
        ForgeCliProvider::Gitlab => gitlab::resolve_auth_context(host, Some(login))?
            .and_then(|auth| {
                auth.git_http_authorization
                    .strip_prefix("oauth2:")
                    .map(str::to_string)
            })
            .ok_or_else(|| format!("O glab não disse o token de {login}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_host_is_read_however_it_is_written() {
        assert_eq!(
            host_of(" https://GitLab.acme.com/grupo/app ").as_deref(),
            Some("gitlab.acme.com")
        );
        assert_eq!(
            host_of("ghe.acme.com:8443").as_deref(),
            Some("ghe.acme.com:8443")
        );
        for bad in ["", "acme", "-h.acme.com", "a b.com", "x.com;ls"] {
            assert_eq!(host_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_a_gitlab_of_ones_own_needs_a_token() {
        assert_eq!(way(ForgeCliProvider::Github, "github.com"), Way::Code);
        assert_eq!(way(ForgeCliProvider::Github, "ghe.acme.com"), Way::Code);
        assert_eq!(way(ForgeCliProvider::Gitlab, "gitlab.com"), Way::Code);
        assert_eq!(way(ForgeCliProvider::Gitlab, "gitlab.acme.com"), Way::Token);
    }

    #[test]
    fn a_token_that_cannot_work_is_refused_with_the_reason() {
        let host = "gitlab.acme.com";
        assert_eq!(
            gitlab_user(host, StatusCode::OK, &json!({ "username": "ana" })),
            Ok("ana".into())
        );
        assert!(gitlab_user(host, StatusCode::UNAUTHORIZED, &json!({}))
            .unwrap_err()
            .contains("não aceitou"));
        assert!(gitlab_user(host, StatusCode::FORBIDDEN, &json!({}))
            .unwrap_err()
            .contains("permissão api"));
        assert_eq!(
            missing_scope(&json!({ "scopes": ["read_user"] })),
            Some("api")
        );
        assert_eq!(missing_scope(&json!({ "scopes": ["api"] })), None);
        assert_eq!(missing_scope(&json!({})), None);
    }
}
