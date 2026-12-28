//! The project's account for the agent working in it. `gh` answers as the
//! account signed in last, whatever the project; with more than one signed
//! in, the agent gets its project's through the environment `gh` reads
//! first (and `git push` over HTTPS, where `gh` is git's credential helper).
//!
//! With one account there is nothing to choose, and nothing is given.
//! `glab` keeps one account per host and finds the host by the remote, so
//! GitLab needs nothing either.

use std::path::PathBuf;

use dcc_core::domain::workspace::Workspace;
use dcc_core::ports::RepositoryRepo;

use crate::db::SqliteWorkspaceRepo;
use crate::forge::github;
use crate::forge::remote::parse_remote;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentAccount {
    pub host: String,
    pub login: String,
}

/// Whose account the agent of this task uses; `None` leaves `gh` as it is.
pub fn for_task(repo: &SqliteWorkspaceRepo, workspace: &Workspace) -> Option<AgentAccount> {
    // A token DCC was started with is the person's own choice.
    let has_token = ["GH_TOKEN", "GITHUB_TOKEN"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty()));
    if has_token {
        return None;
    }
    let id = dcc_core::domain::repository::RepositoryId(workspace.root_path.clone());
    let repository = futures::executor::block_on(repo.get_repository(&id)).ok()??;
    if repository.forge_provider.as_deref() != Some("github") {
        return None;
    }
    let login = repository.forge_login?;
    let host = parse_remote(repository.remote_url.as_deref()?)?.host;
    // Read at every turn: `gh auth status` would ask GitHub each time.
    let hosts = std::fs::read_to_string(gh_config_dir()?.join("hosts.yml")).ok()?;
    let signed_in = logins(&hosts, &host);
    chosen(host, login, &signed_in)
}

/// Where `gh` keeps who is signed in (its own order of precedence).
fn gh_config_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if let Some(dir) = var("GH_CONFIG_DIR") {
        return Some(dir.into());
    }
    if let Some(dir) = var("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(dir).join("gh"));
    }
    if cfg!(windows) {
        return Some(PathBuf::from(var("AppData")?).join("GitHub CLI"));
    }
    Some(PathBuf::from(var("HOME")?).join(".config").join("gh"))
}

/// The accounts under `users:` of a host in `hosts.yml`. A `gh` before 2.40
/// keeps one per host and writes no such list.
fn logins(hosts: &str, host: &str) -> Vec<String> {
    let mut in_host = false;
    let mut users_at: Option<usize> = None;
    let mut login_at: Option<usize> = None;
    let mut found = Vec::new();
    for line in hosts.lines().filter(|line| !line.trim().is_empty()) {
        let indent = line.len() - line.trim_start().len();
        let key = line.trim().split(':').next().unwrap_or_default();
        let key = key.trim_matches(['"', '\'']);
        if indent == 0 {
            in_host = key == host;
            (users_at, login_at) = (None, None);
        } else if in_host {
            match users_at {
                Some(at) if indent > at => {
                    // Deeper than a login is what `gh` keeps about it.
                    if indent == *login_at.get_or_insert(indent) {
                        found.push(key.to_string());
                    }
                }
                _ => users_at = (key == "users").then_some(indent),
            }
        }
    }
    found
}

fn chosen(host: String, login: String, signed_in: &[String]) -> Option<AgentAccount> {
    (signed_in.len() > 1 && signed_in.contains(&login)).then_some(AgentAccount { host, login })
}

impl AgentAccount {
    /// The variable `gh` reads for this host, with the account's token.
    pub fn env(&self) -> Vec<(String, String)> {
        match github::stored_token(&self.host, &self.login) {
            Ok(token) => vec![(variable(&self.host).to_string(), token)],
            Err(_) => Vec::new(),
        }
    }
}

/// `GH_TOKEN` is for github.com and its `ghe.com` tenants; another server
/// must never get it.
fn variable(host: &str) -> &'static str {
    if host == "github.com" || host.ends_with(".ghe.com") {
        "GH_TOKEN"
    } else {
        "GH_ENTERPRISE_TOKEN"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choose(login: &str, signed_in: &[&str]) -> Option<String> {
        let signed_in: Vec<String> = signed_in.iter().map(ToString::to_string).collect();
        chosen("github.com".into(), login.into(), &signed_in).map(|account| account.login)
    }

    #[test]
    fn only_a_choice_between_accounts_is_given_to_the_agent() {
        assert_eq!(choose("ana", &["ana"]), None);
        assert_eq!(choose("ana", &["bia", "ana"]).as_deref(), Some("ana"));
        // Signed out since: `gh` answers as it can, and the task's own
        // context says the account is gone.
        assert_eq!(choose("ana", &["bia", "caio"]), None);
    }

    #[test]
    fn the_accounts_are_read_from_what_gh_keeps() {
        let hosts = "github.com:\n    git_protocol: ssh\n    users:\n        ana:\n            oauth_token: x\n        \"123\":\n    user: ana\ngithub.acme.com:\n    users:\n        bia:\n    user: bia\n";
        assert_eq!(logins(hosts, "github.com"), ["ana", "123"]);
        assert_eq!(logins(hosts, "github.acme.com"), ["bia"]);
        assert!(logins("github.com:\n    user: ana\n", "github.com").is_empty());
        assert!(logins(hosts, "gitlab.com").is_empty());
    }

    #[test]
    fn a_company_server_has_its_own_variable() {
        assert_eq!(variable("github.com"), "GH_TOKEN");
        assert_eq!(variable("acme.ghe.com"), "GH_TOKEN");
        assert_eq!(variable("github.acme.com"), "GH_ENTERPRISE_TOKEN");
    }
}
