//! A machine's agents, for its page on Máquinas: what the machine's own
//! catalog says of each CLI there, read the way the person reads it
//! (ready, not installed, needs signing in, off, or a problem in its own
//! words), and who the machine's sign-in is when it tells.

use std::collections::HashMap;

use dcc_core::domain::provider::ProviderDescriptor;
use serde_json::Value;

use super::desktop_api::{ApiError, DesktopApi};
use super::provider_text::{health_reason, setup_message};

/// One CLI on a machine, as its page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentState {
    Ready,
    NotInstalled,
    SignedOut,
    /// Turned off in the machine's DCC.
    Off,
    /// Anything else, in the machine's words.
    Problem(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineAgent {
    pub id: String,
    pub label: String,
    pub state: AgentState,
    /// "email · plano" of the machine's own sign-in, when it says.
    pub signed_in_as: Option<String>,
}

/// The catalog wraps an adapter's error in this.
const WRAPPED: &str = "provider error: ";

pub fn agent_state(provider: &ProviderDescriptor) -> AgentState {
    if !provider.enabled {
        return AgentState::Off;
    }
    let Some(reason) = health_reason(provider) else {
        return AgentState::Ready;
    };
    let reason = reason.strip_prefix(WRAPPED).unwrap_or(reason);
    match setup_message(reason).map(|message| message.key) {
        Some("providerSetup.notInstalled" | "providerSetup.runtimeMissing") => {
            AgentState::NotInstalled
        }
        Some("providerSetup.notSignedIn" | "providerSetup.notSignedInCommand") => {
            AgentState::SignedOut
        }
        _ => AgentState::Problem(reason.to_string()),
    }
}

/// The CLI's own installer, as its maker publishes it: into the home of the
/// machine's user, without sudo. `None` where DCC knows of none (Antigravity
/// needs its ACP runtime, which its installer is not known to bring).
pub fn install_command(provider_id: &str) -> Option<&'static str> {
    Some(match provider_id {
        "claude_code" => "curl -fsSL https://claude.ai/install.sh | bash",
        "codex" => "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        "cursor" => "curl https://cursor.com/install -fsS | bash",
        "grok" => "curl -fsSL https://x.ai/cli/unified/install.sh | bash",
        "droid" => "curl -fsSL https://app.factory.ai/cli | sh",
        // npm only: it needs Node 20 or newer there.
        "gemini" => {
            if crate::i18n::spoken() == crate::i18n::Locale::En {
                "if command -v npm >/dev/null 2>&1; then npm install -g @google/gemini-cli; \
             else echo \"The Gemini CLI needs Node 20 or newer on this machine.\"; false; fi"
            } else {
                "if command -v npm >/dev/null 2>&1; then npm install -g @google/gemini-cli; \
             else echo \"O Gemini CLI precisa do Node 20 ou mais novo nesta máquina.\"; false; fi"
            }
        }
        _ => return None,
    })
}

/// How the CLI signs in from a terminal with no browser of its own: a code
/// to type on a page, or a link that opens in this computer's browser.
pub fn login_command(provider_id: &str) -> Option<&'static str> {
    Some(match provider_id {
        "claude_code" => "claude auth login",
        "codex" => "codex login --device-auth",
        "cursor" => "NO_OPEN_BROWSER=1 cursor-agent login",
        "grok" => "grok login --device-auth",
        _ => return None,
    })
}

/// `'…'` for a POSIX shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The line typed in the machine's shell: the command from the home folder,
/// then a pause so what it printed can be read. Its shell ends with it, so
/// nothing is left running there (a machine with tmux keeps a session per
/// terminal until its shell ends).
pub fn machine_line(command: &str) -> String {
    let script = format!(
        "{command}; echo; echo \"{}\"; read -r -t 600",
        crate::i18n::say("machines.setup.pressEnter")
    );
    format!("cd ~ && exec bash -lc {}", quoted(&script))
}

/// A CLI of a machine with a newer release, and what updates it there.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineCliUpdate {
    pub provider_id: String,
    pub installed: String,
    pub latest: String,
    pub terminal_command: String,
}

/// An agent CLI found there: its version and the folder it runs from.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliVersion {
    pub provider_id: String,
    pub version: String,
    pub folder: String,
}

/// What `/api/v1/cli-updates` answers: the newer releases and, by provider,
/// every CLI found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliCheck {
    pub updates: Vec<MachineCliUpdate>,
    pub installed: HashMap<String, CliVersion>,
}

/// A machine's catalog as its DCC reads it, and "email · plano" of who
/// each ready agent there is signed in as, where it says.
pub struct MachineCatalog {
    pub providers: Vec<ProviderDescriptor>,
    pub who: HashMap<String, String>,
}

impl DesktopApi {
    /// The agents of this API's computer, as its own DCC sees them.
    pub fn machine_providers(&self) -> Result<Vec<ProviderDescriptor>, ApiError> {
        let catalog = self.get("/api/v1/mobile/catalog?own=1")?;
        serde_json::from_value(
            catalog
                .get("providers")
                .cloned()
                .unwrap_or(Value::Array(Vec::new())),
        )
        .map_err(|error| ApiError::Failed(error.to_string()))
    }

    /// This API's machine's catalog (`self` is a machine's API). Who each
    /// ready agent is signed in as is asked one by one; a machine whose DCC
    /// does not answer that (older than 0.3.26) just does not say.
    pub fn machine_catalog(&self) -> Result<MachineCatalog, ApiError> {
        let providers = self.machine_providers()?;
        let who = providers
            .iter()
            .filter(|provider| {
                agent_state(provider) == AgentState::Ready
                    && provider.capabilities.supports_accounts
            })
            .filter_map(|provider| {
                let status = self.provider_account_status(&provider.id.0, None).ok()?;
                Some((provider.id.0.clone(), status.who()?))
            })
            .collect();
        Ok(MachineCatalog { providers, who })
    }

    /// This API's machine's CLIs with a newer release (its DCC runs each
    /// one's version and asks its registry, so it takes a moment).
    pub fn machine_cli_updates(&self) -> Result<CliCheck, ApiError> {
        let value = self.request_waiting(
            "GET",
            "/api/v1/cli-updates",
            None,
            std::time::Duration::from_secs(90),
        )?;
        let updates = serde_json::from_value(value.get("updates").cloned().unwrap_or(Value::Null))
            .map_err(|error| ApiError::Failed(error.to_string()))?;
        // A DCC older than 0.3.28 does not say the versions.
        let installed: Vec<CliVersion> =
            serde_json::from_value(value.get("installed").cloned().unwrap_or(Value::Null))
                .unwrap_or_default();
        Ok(CliCheck {
            updates,
            installed: installed
                .into_iter()
                .map(|cli| (cli.provider_id.clone(), cli))
                .collect(),
        })
    }

    /// The machine's agents, ready ones first in the catalog's order.
    pub fn machine_agents(&self, machine_id: &str) -> Result<Vec<MachineAgent>, ApiError> {
        let MachineCatalog { providers, mut who } =
            self.on_machine(machine_id).machine_catalog()?;
        let mut agents: Vec<MachineAgent> = providers
            .iter()
            .map(|provider| MachineAgent {
                id: provider.id.0.clone(),
                label: provider.label.clone(),
                state: agent_state(provider),
                signed_in_as: who.remove(&provider.id.0),
            })
            .collect();
        agents.sort_by_key(|agent| agent.state != AgentState::Ready);
        Ok(agents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn provider(health: Value) -> ProviderDescriptor {
        serde_json::from_value(json!({
            "id": "codex", "label": "Codex", "description": "", "models": [],
            "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
                "vision": true, "resumable": true, "experimental": false,
                "canBeDelegationTarget": true, "canRequestDelegation": true,
                "supportsReadOnlyDelegation": true, "supportsEditDelegation": true },
            "health": health, "enabled": true, "stable": true
        }))
        .unwrap()
    }

    #[test]
    fn a_machines_agents_read_as_the_vps_reports_them() {
        let read =
            |reason: &str| agent_state(&provider(json!({ "Unhealthy": { "reason": reason } })));
        assert_eq!(agent_state(&provider(json!("Healthy"))), AgentState::Ready);
        // What the VPS answered on 2026-12-15, wrapped or not.
        assert_eq!(
            read(
                "provider error: failed to execute cursor-agent: No such file or directory (os error 2)"
            ),
            AgentState::NotInstalled
        );
        assert_eq!(
            read("failed to execute gemini: No such file or directory (os error 2)"),
            AgentState::NotInstalled
        );
        let antigravity = provider(json!({ "Degraded": { "reason":
            "The official Antigravity ACP runtime is not on PATH; configure its executable path before starting a session." } }));
        assert_eq!(agent_state(&antigravity), AgentState::NotInstalled);
        assert_eq!(
            read("Grok is not signed in: run `grok login` first"),
            AgentState::SignedOut
        );
        assert_eq!(
            read("provider error: Could not detect the installed Codex CLI version."),
            AgentState::Problem("Could not detect the installed Codex CLI version.".into())
        );
        let mut off = provider(json!("Healthy"));
        off.enabled = false;
        assert_eq!(agent_state(&off), AgentState::Off);
    }

    #[test]
    fn the_line_typed_on_a_machine_runs_once_and_ends_its_shell() {
        let line = machine_line(install_command("claude_code").unwrap());
        assert_eq!(
            line,
            "cd ~ && exec bash -lc 'curl -fsSL https://claude.ai/install.sh | bash; echo; \
             echo \"Terminou. Aperte Enter para fechar.\"; read -r -t 600'"
        );
        // A quote inside survives the outer one.
        assert!(machine_line("echo 'oi'").contains(r"echo '\''oi'\''"));
        assert_eq!(login_command("codex"), Some("codex login --device-auth"));
        assert_eq!(install_command("antigravity"), None);
        assert_eq!(login_command("gemini"), None);
    }

    #[test]
    fn a_ready_agent_says_who_signed_in_on_the_machine() {
        use crate::test_support::fake_desktop_routes;
        let mut ready = provider(json!("Healthy"));
        ready.id = dcc_core::domain::provider::ProviderId("claude_code".into());
        ready.label = "Claude Code".into();
        ready.capabilities.supports_accounts = true;
        let missing = provider(
            json!({ "Unhealthy": { "reason": "failed to execute codex: No such file or directory" } }),
        );
        let catalog =
            json!({ "providers": [missing, ready], "repositories": [], "workspaces": [] });
        let (port, server) = fake_desktop_routes(vec![
            (
                "/api/v1/machines/m-1/proxy/api/v1/mobile/catalog?own=1",
                200,
                catalog.to_string(),
            ),
            (
                "/api/v1/machines/m-1/proxy/api/v1/provider-accounts/status",
                200,
                json!({ "status": { "loggedIn": true, "email": "ana@zedy.com", "plan": "max" } })
                    .to_string(),
            ),
        ]);
        let agents = DesktopApi::new(port, "k").machine_agents("m-1").unwrap();
        let seen = server.join().unwrap();
        assert_eq!(agents[0].label, "Claude Code");
        assert_eq!(
            agents[0].signed_in_as.as_deref(),
            Some("ana@zedy.com · max")
        );
        assert_eq!(agents[1].state, AgentState::NotInstalled);
        assert_eq!(agents[1].signed_in_as, None);
        // Only the ready one with accounts is asked.
        assert_eq!(seen.len(), 2);
        assert!(seen[1].1.contains("claude_code"));
    }
}
