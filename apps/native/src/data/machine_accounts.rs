//! A machine's accounts as Provedores shows them "na VPS" (the mockup's
//! screen 1, `docs/mockups/provedores-preparar-maquina.html`, local): its
//! own login and each named account of an agent that keeps several, with
//! who each one is signed in as there. Read through the machine's channel;
//! this Mac's accounts are not touched.

use std::collections::HashMap;

use dcc_core::domain::provider::{ProviderAccount, ProviderDescriptor};
use serde_json::Value;

use super::desktop_api::DesktopApi;
use super::machine_agents::{AgentState, agent_state};
use super::provider_accounts::{AccountStatus, of_provider};

/// (provider, account); `None` is the machine's own login.
pub type Key = (String, Option<String>);

#[derive(Clone, Debug, Default)]
pub struct MachineAccounts {
    pub list: Vec<ProviderAccount>,
    pub status: HashMap<Key, AccountStatus>,
}

impl MachineAccounts {
    /// How many accounts of the agent are signed in there, its own login
    /// counted ("Pronto · 2 contas").
    pub fn signed_in(&self, provider_id: &str) -> usize {
        self.status
            .iter()
            .filter(|((provider, _), status)| provider == provider_id && status.signed_in())
            .count()
    }
}

/// Two letters for the account's round mark ("WP", "ZD").
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let letters: String = match words.as_slice() {
        [] => "?".into(),
        [one] => one.chars().take(2).collect(),
        [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

impl DesktopApi {
    /// The machine's accounts (`self` is the machine's API) and who each
    /// one of an installed agent that keeps several is signed in as.
    pub fn machine_accounts(&self, providers: &[ProviderDescriptor]) -> MachineAccounts {
        // Not `provider_accounts`: that one also keeps this Mac's list.
        let list: Vec<ProviderAccount> = self
            .get("/api/v1/provider-accounts")
            .ok()
            .and_then(|value| {
                serde_json::from_value(value.get("accounts").cloned().unwrap_or(Value::Null)).ok()
            })
            .unwrap_or_default();
        let mut status = HashMap::new();
        for provider in providers.iter().filter(|provider| {
            provider.capabilities.supports_accounts
                && !matches!(agent_state(provider), AgentState::NotInstalled)
        }) {
            let id = provider.id.0.as_str();
            let named = of_provider(&list, id)
                .into_iter()
                .map(|account| Some(account.id.clone()));
            for account in std::iter::once(None).chain(named) {
                if let Ok(read) = self.provider_account_status(id, account.as_deref()) {
                    status.insert((id.to_string(), account), read);
                }
            }
        }
        MachineAccounts { list, status }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use dcc_core::domain::provider::ProviderAccountStatus;

    #[test]
    fn initials_take_first_and_last_words() {
        assert_eq!(initials("Wharley Pessoal"), "WP");
        assert_eq!(initials("Zedy"), "ZE");
        assert_eq!(initials("joão da silva"), "JS");
        assert_eq!(initials(""), "?");
    }

    #[test]
    fn signed_in_counts_only_that_agent() {
        let ready = AccountStatus {
            status: Some(ProviderAccountStatus {
                logged_in: true,
                ..Default::default()
            }),
            login_command: None,
        };
        let mut accounts = MachineAccounts::default();
        accounts
            .status
            .insert(("claude_code".into(), None), ready.clone());
        accounts
            .status
            .insert(("claude_code".into(), Some("a".into())), ready.clone());
        accounts
            .status
            .insert(("claude_code".into(), Some("b".into())), AccountStatus::default());
        accounts.status.insert(("codex".into(), None), ready);
        assert_eq!(accounts.signed_in("claude_code"), 2);
        assert_eq!(accounts.signed_in("codex"), 1);
    }
}
