//! "Preparar a máquina" from this computer (`docs/mockups/
//! provedores-preparar-maquina.html`, local): which agents this Mac uses
//! that the machine lacks, this Mac's git name and e-mail, and the machine's
//! answer to `/api/v1/machine/prepare` while it installs them on its own.

use std::collections::BTreeMap;

use dcc_core::domain::provider::ProviderDescriptor;
use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};
use super::machine_agents::{AgentState, MachineAgent, agent_state};
use super::machine_audio::AudioStep;
use super::machine_browser::BrowserStep;

/// The agents the machine installs itself (`crate::machine_prepare` there).
const INSTALLABLE: [&str; 7] = [
    "claude_code",
    "codex",
    "cursor",
    "grok",
    "droid",
    "gemini",
    "antigravity",
];

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Step {
    Waiting,
    Installing,
    Installed,
    Failed { message: String },
}

impl Step {
    pub fn running(&self) -> bool {
        matches!(self, Step::Waiting | Step::Installing)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum GitStep {
    Copied { name: String, email: String },
    Kept { name: String, email: String },
    Failed { message: String },
}

/// "Programas do GitHub e do GitLab" on the machine.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum ProgramsStep {
    Missing,
    Waiting,
    Installing,
    Installed,
    Failed { message: String },
}

impl ProgramsStep {
    pub fn running(&self) -> bool {
        matches!(self, ProgramsStep::Waiting | ProgramsStep::Installing)
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    #[serde(default)]
    pub agents: BTreeMap<String, Step>,
    #[serde(default)]
    pub git: Option<GitStep>,
    /// Understanding an attached audio; `None` from a machine that cannot.
    #[serde(default)]
    pub audio: Option<AudioStep>,
    /// The machine's own browser; `None` from a machine that does not say.
    #[serde(default)]
    pub browser: Option<BrowserStep>,
    /// `gh` and `glab`; `None` from a machine that does not install them.
    #[serde(default)]
    pub programs: Option<ProgramsStep>,
}

impl Snapshot {
    pub fn running(&self) -> bool {
        self.agents_running()
            || self.audio.as_ref().is_some_and(AudioStep::running)
            || self.browser.as_ref().is_some_and(BrowserStep::running)
            || self.programs.as_ref().is_some_and(ProgramsStep::running)
    }

    pub fn agents_running(&self) -> bool {
        self.agents.values().any(Step::running)
    }
}

/// This Mac's `git config --global` name and e-mail, when both are set.
pub fn mac_git_identity() -> Option<(String, String)> {
    let read = |key: &str| {
        let output = std::process::Command::new("git")
            .args(["config", "--global", "--get", key])
            .output()
            .ok()?;
        let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!value.is_empty()).then_some(value)
    };
    Some((read("user.name")?, read("user.email")?))
}

/// The agents this Mac uses (on and installed here), in its catalog order.
pub fn uses(this_mac: &[ProviderDescriptor]) -> Vec<String> {
    this_mac
        .iter()
        .filter(|provider| {
            !matches!(
                agent_state(provider),
                AgentState::Off | AgentState::NotInstalled
            )
        })
        .map(|provider| provider.id.0.clone())
        .collect()
}

/// The agents this Mac uses that the machine does not have and installs
/// itself, in this Mac's catalog order.
pub fn wanted(this_mac: &[ProviderDescriptor], machine: &[MachineAgent]) -> Vec<String> {
    uses(this_mac)
        .into_iter()
        .filter(|id| INSTALLABLE.contains(&id.as_str()))
        .filter(|id| {
            machine
                .iter()
                .any(|agent| &agent.id == id && agent.state == AgentState::NotInstalled)
        })
        .collect()
}

/// Whether the machine installs this agent itself.
pub fn installable(provider_id: &str) -> bool {
    INSTALLABLE.contains(&provider_id)
}

/// What else the machine downloads, after the agents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    /// What it needs to understand an attached audio.
    pub audio: bool,
    /// Its own browser, once its sandbox is allowed.
    pub browser: bool,
    /// `gh` and `glab`, for the code accounts.
    pub programs: bool,
}

impl DesktopApi {
    /// Asks this API's machine to install `agents` and take `git` as its
    /// own when it has none, and `extras` (`self` is a machine's API).
    pub fn machine_prepare(
        &self,
        agents: &[String],
        git: Option<(String, String)>,
        extras: Extras,
    ) -> Result<Snapshot, ApiError> {
        let git = git.map(|(name, email)| json!({ "name": name, "email": email }));
        let value = self.post(
            "/api/v1/machine/prepare",
            &json!({
                "agents": agents,
                "git": git,
                "audio": extras.audio,
                "browser": extras.browser,
                "programs": extras.programs,
            }),
        )?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    /// How far this API's machine got.
    pub fn machine_prepare_status(&self) -> Result<Snapshot, ApiError> {
        let value = self.get("/api/v1/machine/prepare")?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn provider(id: &str, enabled: bool, health: Value) -> ProviderDescriptor {
        serde_json::from_value(json!({
            "id": id, "label": id, "description": "", "models": [],
            "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
                "vision": true, "resumable": true, "experimental": false,
                "canBeDelegationTarget": true, "canRequestDelegation": true,
                "supportsReadOnlyDelegation": true, "supportsEditDelegation": true },
            "health": health, "enabled": enabled, "stable": true
        }))
        .unwrap()
    }

    fn agent(id: &str, state: AgentState) -> MachineAgent {
        MachineAgent {
            id: id.into(),
            label: id.into(),
            state,
            signed_in_as: None,
        }
    }

    #[test]
    fn the_machine_installs_what_this_mac_uses_and_it_lacks() {
        let missing = json!({ "Unhealthy": { "reason":
            "failed to execute gemini: No such file or directory (os error 2)" } });
        let signed_out =
            json!({ "Unhealthy": { "reason": "Grok is not signed in: run `grok login` first" } });
        let this_mac = [
            provider("claude_code", true, json!("Healthy")),
            provider("codex", true, json!("Healthy")),
            // Installed here but signed out: still used.
            provider("grok", true, signed_out),
            // Not installed here, or turned off: not used.
            provider("gemini", true, missing),
            provider("droid", false, json!("Healthy")),
            provider("nope", true, json!("Healthy")),
        ];
        let machine = [
            agent("claude_code", AgentState::Ready),
            agent("codex", AgentState::NotInstalled),
            agent("grok", AgentState::NotInstalled),
            agent("gemini", AgentState::NotInstalled),
            agent("droid", AgentState::NotInstalled),
            agent("nope", AgentState::NotInstalled),
        ];
        assert_eq!(wanted(&this_mac, &machine), ["codex", "grok"]);
    }

    #[test]
    fn the_machines_answer_reads_by_state() {
        let snapshot: Snapshot = serde_json::from_value(json!({
            "agents": {
                "codex": { "state": "installing" },
                "gemini": { "state": "failed", "message": "sem rede" },
                "grok": { "state": "installed" },
            },
            "git": { "state": "kept", "name": "W", "email": "w@x" },
        }))
        .unwrap();
        assert!(snapshot.running());
        assert_eq!(
            snapshot.agents["gemini"],
            Step::Failed {
                message: "sem rede".into()
            }
        );
        // The audio comes after the agents: they can be done while it runs.
        let audio: Snapshot = serde_json::from_value(json!({
            "agents": { "codex": { "state": "installed" } },
            "git": null,
            "audio": { "state": "installing", "percent": 42 },
        }))
        .unwrap();
        assert_eq!(audio.audio, Some(AudioStep::Installing { percent: 42 }));
        assert!(audio.running() && !audio.agents_running());
        let programs: Snapshot = serde_json::from_value(json!({
            "programs": { "state": "failed", "message": "sem rede" },
        }))
        .unwrap();
        assert!(!programs.running());
        assert!(matches!(
            programs.programs,
            Some(ProgramsStep::Failed { .. })
        ));
        // An older machine answers nothing of it.
        let empty: Snapshot = serde_json::from_value(json!({})).unwrap();
        assert!(!empty.running() && empty.audio.is_none());
    }
}
