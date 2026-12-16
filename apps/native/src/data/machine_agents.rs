//! A machine's agents, for its page on Máquinas: what the machine's own
//! catalog says of each CLI there, read the way the person reads it
//! (ready, not installed, needs signing in, off, or a problem in its own
//! words), and who the machine's sign-in is when it tells.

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

impl DesktopApi {
    /// The machine's agents, ready ones first in the catalog's order. Who
    /// each ready one is signed in as is asked one by one; a machine whose
    /// DCC does not answer that yet (older than this) just does not say.
    pub fn machine_agents(&self, machine_id: &str) -> Result<Vec<MachineAgent>, ApiError> {
        let machine = self.on_machine(machine_id);
        let catalog = machine.get("/api/v1/mobile/catalog")?;
        let providers: Vec<ProviderDescriptor> = serde_json::from_value(
            catalog
                .get("providers")
                .cloned()
                .unwrap_or(Value::Array(Vec::new())),
        )
        .map_err(|error| ApiError::Failed(error.to_string()))?;
        let mut agents: Vec<MachineAgent> = providers
            .iter()
            .map(|provider| {
                let state = agent_state(provider);
                let signed_in_as = (state == AgentState::Ready
                    && provider.capabilities.supports_accounts)
                    .then(|| machine.provider_account_status(&provider.id.0, None).ok())
                    .flatten()
                    .and_then(|status| status.who());
                MachineAgent {
                    id: provider.id.0.clone(),
                    label: provider.label.clone(),
                    state,
                    signed_in_as,
                }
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
                "/api/v1/machines/m-1/proxy/api/v1/mobile/catalog",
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
