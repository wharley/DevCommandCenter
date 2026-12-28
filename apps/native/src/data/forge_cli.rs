//! A task's Detalhes: who the GitHub and GitLab CLIs are signed in as on
//! its host and the login DCC uses there. Over `/api/v1/forge/*`.

use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi};

/// `ForgeCliProvider`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Forge {
    Github,
    Gitlab,
}

impl Forge {
    pub fn key(self) -> &'static str {
        match self {
            Forge::Github => "github",
            Forge::Gitlab => "gitlab",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Forge::Github => "GitHub",
            Forge::Gitlab => "GitLab",
        }
    }

    /// `DEFAULT_FORGE_HOSTS`
    pub fn default_host(self) -> &'static str {
        match self {
            Forge::Github => "github.com",
            Forge::Gitlab => "gitlab.com",
        }
    }

    /// `normalizeForgeHost`
    pub fn host(self, typed: &str) -> String {
        let typed = typed.trim();
        if typed.is_empty() {
            self.default_host().to_string()
        } else {
            typed.to_string()
        }
    }
}

/// `ForgeCliAccountEntry`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CliAccount {
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

impl CliAccount {
    /// `name · @login`, or the login.
    pub fn label(&self) -> String {
        match &self.name {
            Some(name) if !name.is_empty() => format!("{name} · @{}", self.login),
            _ => self.login.clone(),
        }
    }
}

/// `ForgeCliAccountsOutput`
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CliAccounts {
    /// `ready` | `error`
    pub status: String,
    pub login: Option<String>,
    pub selected_login: Option<String>,
    pub accounts: Vec<CliAccount>,
}

impl CliAccounts {
    pub fn ready(&self) -> bool {
        self.status == "ready"
    }

    /// The chosen login while it is still signed in, else the CLI's own,
    /// else the first.
    pub fn effective_login(&self) -> Option<String> {
        self.selected_login
            .clone()
            .filter(|login| self.accounts.iter().any(|account| &account.login == login))
            .or_else(|| self.login.clone())
            .or_else(|| self.accounts.first().map(|account| account.login.clone()))
    }

    pub fn logins(&self) -> Vec<String> {
        self.accounts
            .iter()
            .map(|account| account.login.clone())
            .collect()
    }
}

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    /// `getForgeCliAccounts`
    pub fn forge_cli_accounts(
        &self,
        forge: Forge,
        host: &str,
        force: bool,
    ) -> Result<CliAccounts, ApiError> {
        decode(self.post(
            "/api/v1/forge/accounts",
            &json!({ "provider": forge.key(), "host": forge.host(host), "forceRefresh": force }),
        )?)
    }

    /// `setForgeCliSelectedLogin`
    pub fn select_forge_login(
        &self,
        forge: Forge,
        host: &str,
        login: &str,
    ) -> Result<(), ApiError> {
        self.post(
            "/api/v1/forge/select-login",
            &json!({ "provider": forge.key(), "host": forge.host(host), "login": login }),
        )
        .map(|_| ())
    }

    /// `retryRepositoryForgeBinding`: the repository bound again to a login
    /// now signed in; which one, if any.
    pub fn retry_forge_binding(&self, repository_id: &str) -> Result<Option<String>, ApiError> {
        let value = self.post(
            "/api/v1/forge/retry-binding",
            &json!({ "repositoryId": repository_id }),
        )?;
        Ok(value
            .get("login")
            .and_then(Value::as_str)
            .map(str::to_string))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_logins_read_like_the_desktop() {
        assert_eq!(Forge::Github.host("  "), "github.com");
        let accounts: CliAccounts = serde_json::from_value(json!({
            "provider": "github", "cliName": "gh", "hostname": "github.com",
            "status": "ready", "login": "ana", "selectedLogin": "gone",
            "accounts": [
                { "login": "ana", "name": "Ana Lima", "email": "ana@x.com", "active": true, "selected": false },
                { "login": "bia", "active": false, "selected": false },
            ],
            "message": "ok", "loginCommand": "gh auth login",
        }))
        .unwrap();
        assert!(accounts.ready());
        // The chosen login is no longer signed in: the CLI's own.
        assert_eq!(accounts.effective_login().as_deref(), Some("ana"));
        assert_eq!(accounts.accounts[0].label(), "Ana Lima · @ana");
        assert_eq!(accounts.accounts[1].label(), "bia");
    }
}
