//! Adding a server from the Máquinas page (`/api/v1/servers`): the
//! `~/.ssh/config` names to suggest, the machine's key to confirm ("É esta
//! a máquina?"), and the install-then-pair job whose steps the card shows.

use crate::i18n::say;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi, encode};

/// Reading a machine's key waits for `ssh-keyscan` (up to 15 s there).
const SCAN_WAIT: Duration = Duration::from_secs(40);

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SshHost {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: String,
}

/// What the form says of the machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerAddress {
    pub address: String,
    pub port: Option<u16>,
    pub user: String,
}

impl ServerAddress {
    fn body(&self) -> serde_json::Map<String, Value> {
        let mut body = serde_json::Map::new();
        body.insert("address".into(), json!(self.address.trim()));
        if let Some(port) = self.port {
            body.insert("port".into(), json!(port));
        }
        if !self.user.trim().is_empty() {
            body.insert("user".into(), json!(self.user.trim()));
        }
        body
    }
}

/// The machine's key against the ones this Mac keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostTrust {
    Known,
    /// First time: confirm `fingerprint` (`kind` is `ssh-ed25519`…).
    Unknown {
        kind: String,
        fingerprint: String,
    },
    /// Seen with another key before.
    Changed {
        kind: String,
        before: String,
        fingerprint: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerCheck {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub trust: HostTrust,
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn parse_check(value: &Value) -> Result<ServerCheck, ApiError> {
    let target = value.get("target").cloned().unwrap_or(Value::Null);
    let trust = value.get("trust").cloned().unwrap_or(Value::Null);
    let trust = match trust.get("state").and_then(Value::as_str) {
        Some("known") => HostTrust::Known,
        Some("unknown") => HostTrust::Unknown {
            kind: text(&trust, "kind"),
            fingerprint: text(&trust, "fingerprint"),
        },
        Some("changed") => HostTrust::Changed {
            kind: text(&trust, "kind"),
            before: text(&trust, "before"),
            fingerprint: text(&trust, "fingerprint"),
        },
        _ => return Err(ApiError::Failed(say("machines.server.noKey"))),
    };
    Ok(ServerCheck {
        host: text(&target, "host"),
        port: target.get("port").and_then(Value::as_u64).unwrap_or(22) as u16,
        user: text(&target, "user"),
        trust,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobStep {
    /// `probe`, `user`, `engine`, `service`, `pair`.
    pub step: String,
    /// `running`, `done`, `failed`.
    pub state: String,
    pub detail: Option<String>,
    pub seconds: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobProblem {
    pub blocking: bool,
    pub what: String,
    pub fix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobOutcome {
    /// `running`, `ready`, `installed`, `failed`, `stopped`.
    pub state: String,
    pub machine_id: Option<String>,
    pub version: Option<String>,
    pub reason: Option<String>,
    pub changed: Option<bool>,
    pub details: Option<String>,
    pub problems: Vec<JobProblem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerJob {
    pub id: String,
    pub name: String,
    pub address: String,
    pub steps: Vec<JobStep>,
    pub outcome: JobOutcome,
}

impl ServerJob {
    pub fn running(&self) -> bool {
        self.outcome.state == "running"
    }
}

fn job(value: Value) -> Result<ServerJob, ApiError> {
    serde_json::from_value(value.get("job").cloned().unwrap_or(Value::Null))
        .map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    pub fn ssh_hosts(&self) -> Result<Vec<SshHost>, ApiError> {
        let value = self.get("/api/v1/servers/ssh-hosts")?;
        serde_json::from_value(value.get("hosts").cloned().unwrap_or(Value::Null))
            .map_err(|error| ApiError::Failed(error.to_string()))
    }

    pub fn check_server(&self, address: &ServerAddress) -> Result<ServerCheck, ApiError> {
        let body = Value::Object(address.body());
        let value =
            self.request_waiting("POST", "/api/v1/servers/check", Some(&body), SCAN_WAIT)?;
        parse_check(&value)
    }

    /// Keeps the key with this fingerprint, the one the person saw.
    pub fn trust_server(&self, address: &ServerAddress, fingerprint: &str) -> Result<(), ApiError> {
        let mut body = address.body();
        body.insert("fingerprint".into(), json!(fingerprint));
        self.request_waiting(
            "POST",
            "/api/v1/servers/trust",
            Some(&Value::Object(body)),
            SCAN_WAIT,
        )
        .map(|_| ())
    }

    /// Starts installing and pairing; `password` is used once and not kept.
    pub fn add_server(
        &self,
        address: &ServerAddress,
        name: &str,
        password: Option<&str>,
    ) -> Result<ServerJob, ApiError> {
        let mut body = address.body();
        body.insert("name".into(), json!(name.trim()));
        if let Some(password) = password.filter(|password| !password.is_empty()) {
            body.insert("password".into(), json!(password));
        }
        job(self.request_waiting(
            "POST",
            "/api/v1/servers",
            Some(&Value::Object(body)),
            SCAN_WAIT,
        )?)
    }

    pub fn server_job(&self, id: &str) -> Result<ServerJob, ApiError> {
        job(self.get(&format!("/api/v1/servers/jobs/{}", encode(id)))?)
    }

    pub fn stop_server_job(&self, id: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/servers/jobs/{}/stop", encode(id)),
            &json!({}),
        )
        .map(|_| ())
    }

    /// "Conectar de novo": pairs again without installing.
    pub fn pair_server_again(&self, id: &str) -> Result<ServerJob, ApiError> {
        job(self.post(
            &format!("/api/v1/servers/jobs/{}/pair", encode(id)),
            &json!({}),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_never_seen_or_changed_is_asked_about() {
        let unknown = json!({
            "target": { "host": "203.0.113.10", "port": 22, "user": "root" },
            "trust": { "state": "unknown", "kind": "ssh-ed25519", "fingerprint": "SHA256:x" },
        });
        let check = parse_check(&unknown).unwrap();
        assert_eq!(check.user, "root");
        assert_eq!(
            check.trust,
            HostTrust::Unknown {
                kind: "ssh-ed25519".into(),
                fingerprint: "SHA256:x".into()
            }
        );
        let changed = json!({ "target": {}, "trust": { "state": "changed", "before": "a", "fingerprint": "b" } });
        assert!(matches!(
            parse_check(&changed).unwrap().trust,
            HostTrust::Changed { .. }
        ));
    }

    #[test]
    fn a_users_in_the_address_or_its_field_is_sent_only_when_given() {
        let address = ServerAddress {
            address: " srv ".into(),
            port: None,
            user: " ".into(),
        };
        assert_eq!(Value::Object(address.body()), json!({ "address": "srv" }));
        let job = job(json!({ "job": { "id": "j", "outcome": { "state": "failed", "changed": false, "problems": [] } } })).unwrap();
        assert!(!job.running());
        assert_eq!(job.outcome.changed, Some(false));
    }
}
