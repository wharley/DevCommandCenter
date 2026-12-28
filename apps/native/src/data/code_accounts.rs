//! "Contas de código" (`docs/mockups/contas-de-codigo.html`, local): the
//! GitHub and GitLab accounts signed in on this computer or on a machine,
//! the code hosts the projects are on, and what each host still needs. The
//! routes are each computer's own (`/api/v1/machine/code-accounts`); a
//! `DesktopApi` on a machine asks that machine.

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi, encode};
use super::forge_cli::Forge;

/// Every account is tried at its host, each in its own time.
const LIST_WAIT: Duration = Duration::from_secs(90);
/// The first account of a machine may install the forge's program first.
const ENTER_WAIT: Duration = Duration::from_secs(420);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginState {
    Connected,
    Expired,
    Unreachable,
}

/// Why an account of this Mac does not go to a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stays {
    Expired,
    /// It renews itself: on two computers, one would sign the other out.
    Renews,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CodeAccount {
    pub provider: Forge,
    pub host: String,
    /// Empty when the CLI only knows the host.
    pub login: String,
    pub state: LoginState,
    #[serde(default)]
    pub renews: bool,
    #[serde(default)]
    pub projects: usize,
    /// Only on the list of what goes to a machine.
    #[serde(default)]
    pub stays: Option<Stays>,
}

impl CodeAccount {
    /// How the screens call it.
    pub fn name(&self) -> String {
        if self.login.is_empty() {
            format!("Conta do {}", self.provider.label())
        } else {
            self.login.clone()
        }
    }

    pub fn travels(&self) -> bool {
        self.state != LoginState::Expired && !self.renews && !self.login.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CodeHost {
    pub provider: Forge,
    pub host: String,
    pub projects: usize,
}

/// What a computer answers of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Accounts {
    #[serde(default)]
    pub accounts: Vec<CodeAccount>,
    #[serde(default)]
    pub hosts: Vec<CodeHost>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    Code,
    Token,
}

/// What a host is, before anyone signs in to it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCheck {
    pub host: String,
    pub reaches: bool,
    pub provider: Option<Forge>,
    pub way: Option<Way>,
    pub token_page: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Carried {
    pub provider: Forge,
    pub host: String,
    pub login: String,
    pub error: Option<String>,
}

/// Who would clone a project on a machine, or what is missing there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct WhoClones {
    pub clones: bool,
    /// `None`: it needs no account there.
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub provider: Option<Forge>,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub logins: Vec<String>,
    #[serde(default)]
    pub reaches: bool,
}

/// Whether the place reaches a host, once asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaches {
    Asking,
    Yes,
    /// It does not; `mac` when this Mac does.
    No {
        mac: bool,
    },
}

/// One card of the screen, and one row of "Preparar a máquina".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCard {
    pub provider: Forge,
    pub host: String,
    pub accounts: Vec<CodeAccount>,
    /// Projects of this Mac on it.
    pub projects: usize,
    pub reaches: Reaches,
    /// Accounts of this Mac that can go to the machine shown.
    pub to_carry: usize,
}

impl HostCard {
    pub fn connected(&self) -> bool {
        self.accounts
            .iter()
            .any(|account| account.state == LoginState::Connected)
    }

    pub fn unreachable(&self) -> bool {
        matches!(self.reaches, Reaches::No { .. })
    }
}

/// The hosts the place shows: the ones with an account there and the ones
/// this Mac's projects use. `machine` is what a machine answered; without
/// it, the place is this Mac.
pub fn cards(
    mac: &Accounts,
    machine: Option<&Accounts>,
    checks: &HashMap<String, Reaches>,
) -> Vec<HostCard> {
    let place = machine.unwrap_or(mac);
    let mut cards: Vec<HostCard> = Vec::new();
    let known = place
        .accounts
        .iter()
        .map(|account| (account.provider, &account.host))
        .chain(mac.hosts.iter().map(|host| (host.provider, &host.host)));
    for (provider, host) in known {
        if cards.iter().any(|card| &card.host == host) {
            continue;
        }
        let accounts: Vec<CodeAccount> = place
            .accounts
            .iter()
            .filter(|account| &account.host == host)
            .cloned()
            .collect();
        let answered = accounts
            .iter()
            .any(|account| account.state != LoginState::Unreachable);
        cards.push(HostCard {
            provider,
            reaches: if answered {
                Reaches::Yes
            } else {
                checks.get(host).copied().unwrap_or(Reaches::Asking)
            },
            projects: mac
                .hosts
                .iter()
                .find(|used| &used.host == host)
                .map_or(0, |used| used.projects),
            to_carry: match machine {
                Some(_) => mac
                    .accounts
                    .iter()
                    .filter(|account| &account.host == host && account.travels())
                    // One whose login expired there goes again.
                    .filter(|account| {
                        !accounts.iter().any(|there| {
                            there.login == account.login && there.state == LoginState::Connected
                        })
                    })
                    .count(),
                None => 0,
            },
            host: host.clone(),
            accounts,
        });
    }
    cards.sort_by_key(|card| match card.host.as_str() {
        "github.com" => 0,
        "gitlab.com" => 1,
        _ => 2,
    });
    cards
}

/// The hosts whose reach the accounts do not tell.
pub fn to_check(mac: &Accounts, machine: Option<&Accounts>) -> Vec<String> {
    cards(mac, machine, &HashMap::new())
        .into_iter()
        .filter(|card| card.reaches == Reaches::Asking)
        .map(|card| card.host)
        .collect()
}

/// Asks the place about each host, all at once, and this Mac about the ones
/// a machine does not reach.
pub fn check_all(
    place: &DesktopApi,
    mac: Option<&DesktopApi>,
    hosts: &[String],
) -> HashMap<String, Reaches> {
    let reaches =
        |api: &DesktopApi, host: &str| api.check_code_host(host).map(|check| check.reaches).ok();
    std::thread::scope(|scope| {
        let asked: Vec<_> = hosts
            .iter()
            .map(|host| {
                scope.spawn(move || {
                    let answer = match reaches(place, host) {
                        // Not told: nothing is claimed of the network.
                        Some(true) | None => Reaches::Yes,
                        Some(false) => Reaches::No {
                            mac: mac.is_some_and(|mac| reaches(mac, host) == Some(true)),
                        },
                    };
                    (host.clone(), answer)
                })
            })
            .collect();
        asked
            .into_iter()
            .filter_map(|asked| asked.join().ok())
            .collect()
    })
}

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

fn listed(value: &mut Value) -> Value {
    value
        .get_mut("accounts")
        .map(Value::take)
        .unwrap_or(Value::Array(Vec::new()))
}

impl DesktopApi {
    pub fn code_accounts(&self) -> Result<Accounts, ApiError> {
        decode(self.request_waiting("GET", "/api/v1/machine/code-accounts", None, LIST_WAIT)?)
    }

    pub fn check_code_host(&self, host: &str) -> Result<HostCheck, ApiError> {
        decode(self.request_waiting(
            "POST",
            "/api/v1/machine/code-accounts/check",
            Some(&json!({ "host": host })),
            LIST_WAIT,
        )?)
    }

    /// The token goes to the computer that keeps it, and stays only there.
    pub fn enter_with_token(
        &self,
        provider: Forge,
        host: &str,
        token: &str,
    ) -> Result<String, ApiError> {
        let answer = self.request_waiting(
            "POST",
            "/api/v1/machine/code-accounts/token",
            Some(&json!({ "provider": provider.key(), "host": host, "token": token })),
            ENTER_WAIT,
        )?;
        Ok(answer["login"].as_str().unwrap_or_default().to_string())
    }

    pub fn leave_code_account(&self, account: &CodeAccount) -> Result<(), ApiError> {
        self.request_waiting(
            "POST",
            "/api/v1/machine/code-accounts/sign-out",
            Some(&json!({
                "provider": account.provider.key(),
                "host": account.host,
                "login": account.login,
            })),
            LIST_WAIT,
        )
        .map(|_| ())
    }

    /// This Mac's accounts, each with whether it goes to a machine.
    pub fn accounts_to_carry(&self, machine_id: &str) -> Result<Vec<CodeAccount>, ApiError> {
        let mut answer = self.request_waiting("GET", &carry(machine_id), None, LIST_WAIT)?;
        decode(listed(&mut answer))
    }

    pub fn carry_accounts(
        &self,
        machine_id: &str,
        chosen: &[CodeAccount],
    ) -> Result<Vec<Carried>, ApiError> {
        let chosen: Vec<Value> = chosen
            .iter()
            .map(|account| {
                json!({
                    "provider": account.provider.key(),
                    "host": account.host,
                    "login": account.login,
                })
            })
            .collect();
        let mut answer = self.request_waiting(
            "POST",
            &carry(machine_id),
            Some(&json!({ "accounts": chosen })),
            ENTER_WAIT,
        )?;
        decode(listed(&mut answer))
    }

    /// Asked on this Mac, which knows the names its SSH gives the hosts.
    pub fn who_clones(&self, machine_id: &str, url: &str) -> Result<WhoClones, ApiError> {
        decode(self.request_waiting(
            "POST",
            &format!(
                "/api/v1/machines/{}/tasks/clone/account",
                encode(machine_id)
            ),
            Some(&json!({ "repositoryUrl": url })),
            LIST_WAIT,
        )?)
    }
}

fn carry(machine_id: &str) -> String {
    format!(
        "/api/v1/machines/{}/code-accounts/carry",
        encode(machine_id)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(value: Value) -> Accounts {
        serde_json::from_value(value).unwrap()
    }

    fn mac() -> Accounts {
        read(json!({
            "accounts": [
                { "provider": "github", "host": "github.com", "login": "ana",
                  "state": "connected", "active": true, "renews": false, "projects": 3 },
                { "provider": "gitlab", "host": "gitlab.com", "login": "ana",
                  "state": "connected", "active": true, "renews": true, "projects": 0 },
            ],
            "hosts": [
                { "provider": "gitlab", "host": "gitlab.acme.com", "projects": 3 },
                { "provider": "github", "host": "github.com", "projects": 2 },
                { "provider": "gitlab", "host": "gitlab.com", "projects": 1 },
            ],
        }))
    }

    #[test]
    fn a_machine_shows_the_hosts_of_this_macs_projects_and_what_can_go() {
        let there = read(json!({ "accounts": [], "hosts": [] }));
        assert_eq!(
            to_check(&mac(), Some(&there)),
            ["github.com", "gitlab.com", "gitlab.acme.com"]
        );
        let checks = HashMap::from([
            ("github.com".to_string(), Reaches::Yes),
            ("gitlab.acme.com".to_string(), Reaches::No { mac: true }),
        ]);
        let cards = cards(&mac(), Some(&there), &checks);
        let said: Vec<_> = cards
            .iter()
            .map(|card| {
                (
                    card.host.as_str(),
                    card.projects,
                    card.to_carry,
                    card.reaches,
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                ("github.com", 2, 1, Reaches::Yes),
                // Its login renews itself: it stays.
                ("gitlab.com", 1, 0, Reaches::Asking),
                ("gitlab.acme.com", 3, 0, Reaches::No { mac: true }),
            ]
        );
    }

    #[test]
    fn an_account_that_works_there_does_not_go_again() {
        let first = |state: &str| {
            let there = read(json!({ "accounts": [
                { "provider": "github", "host": "github.com", "login": "ana", "state": state },
            ] }));
            cards(&mac(), Some(&there), &HashMap::new()).remove(0)
        };
        let (works, expired) = (first("connected"), first("expired"));
        assert_eq!((works.to_carry, works.connected()), (0, true));
        assert_eq!((expired.to_carry, expired.connected()), (1, false));
        assert_eq!(expired.reaches, Reaches::Yes);
    }

    #[test]
    fn this_mac_shows_its_own() {
        let cards = cards(&mac(), None, &HashMap::new());
        assert_eq!(cards[0].accounts.len(), 1);
        assert!(cards[0].connected() && cards[0].to_carry == 0);
        // A host with projects and no account is there to sign in to.
        assert!(cards[2].accounts.is_empty() && cards[2].projects == 3);
    }

    #[test]
    fn who_clones_reads_an_account_or_what_is_missing() {
        let yes: WhoClones =
            serde_json::from_value(json!({ "clones": true, "login": "ana" })).unwrap();
        assert!(yes.clones && yes.login.as_deref() == Some("ana"));
        let no: WhoClones = serde_json::from_value(json!({ "clones": false,
            "provider": "github", "host": "github.com", "logins": ["ana"], "reaches": true }))
        .unwrap();
        assert_eq!((no.provider, no.logins.len()), (Some(Forge::Github), 1));
    }
}
