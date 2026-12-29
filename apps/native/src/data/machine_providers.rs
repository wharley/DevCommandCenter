//! Provedores' list for a machine (`docs/mockups/provedores-preparar-maquina.html`,
//! screen 1, local): which agents it lists and how each one reads there.
//! The agents this Mac uses, and any the machine has, come first; the rest
//! wait under "Não usados neste Mac" as "Outros CLIs".

use crate::i18n::{say, say_with};
use dcc_core::domain::provider::ProviderDescriptor;

use super::machine_agents::{AgentState, agent_state};
use super::machine_prepare::Snapshot;

/// How an agent reads in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// Green dot ("Pronto · 2 contas").
    Ready(String),
    /// Amber dot and text ("Falta entrar").
    Attention(String),
    /// A spinner, blue text ("Instalando…").
    Running(String),
    /// A hollow dot ("Desligado", "Não instalado").
    Off(String),
}

impl Line {
    pub fn text(&self) -> &str {
        match self {
            Line::Ready(text) | Line::Attention(text) | Line::Running(text) | Line::Off(text) => {
                text
            }
        }
    }
}

/// The agents listed by name, and those left under "Outros CLIs".
pub fn split<'a>(
    catalog: &'a [ProviderDescriptor],
    mac_uses: Option<&[String]>,
    snapshot: &Snapshot,
) -> (Vec<&'a ProviderDescriptor>, Vec<&'a ProviderDescriptor>) {
    catalog.iter().partition(|provider| {
        let id = &provider.id.0;
        agent_state(provider) != AgentState::NotInstalled
            || snapshot.agents.contains_key(id)
            || mac_uses.is_none_or(|uses| uses.contains(id))
    })
}

/// The agent's line there; `signed_in` counts its accounts signed in.
pub fn line(provider: &ProviderDescriptor, snapshot: &Snapshot, signed_in: usize) -> Line {
    if snapshot
        .agents
        .get(&provider.id.0)
        .is_some_and(|step| step.running())
    {
        return Line::Running(say("machines.providers.installing"));
    }
    match agent_state(provider) {
        AgentState::Ready if signed_in > 1 => Line::Ready(say_with(
            "machines.providers.readyAccounts",
            &[("signedIn", &signed_in)],
        )),
        AgentState::Ready => Line::Ready(say("machines.providers.ready")),
        AgentState::SignedOut => Line::Attention(say("machines.providers.signedOut")),
        AgentState::Problem(_) => Line::Attention(say("machines.providers.problem")),
        AgentState::NotInstalled => Line::Off(say("machines.providers.notInstalled")),
        AgentState::Off => Line::Off(say("machines.providers.off")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::machine_prepare::Step;
    use serde_json::json;

    fn provider(id: &str, health: serde_json::Value, enabled: bool) -> ProviderDescriptor {
        serde_json::from_value(json!({
            "id": id, "label": id, "description": "", "models": [],
            "capabilities": { "streaming": true, "mcpSupport": "unsupported", "tools": true,
                "vision": true, "resumable": true, "experimental": false,
                "canBeDelegationTarget": true, "canRequestDelegation": true,
                "supportsReadOnlyDelegation": true, "supportsEditDelegation": true,
                "supportsAccounts": true, "supportsAccountUsage": true },
            "health": health, "enabled": enabled, "stable": true
        }))
        .unwrap()
    }

    fn missing() -> serde_json::Value {
        json!({ "Unhealthy": { "reason": "failed to execute x: No such file or directory (os error 2)" } })
    }

    #[test]
    fn the_mac_s_agents_and_the_installed_come_first() {
        let catalog = vec![
            provider("claude_code", json!("Healthy"), true),
            provider("gemini", missing(), true),
            provider("droid", missing(), true),
            provider("qwen", missing(), true),
        ];
        let mut snapshot = Snapshot::default();
        snapshot.agents.insert("droid".into(), Step::Installing);
        let uses = vec!["claude_code".to_string(), "gemini".to_string()];
        let (shown, others) = split(&catalog, Some(&uses), &snapshot);
        let ids = |list: &[&ProviderDescriptor]| -> Vec<String> {
            list.iter().map(|p| p.id.0.clone()).collect()
        };
        assert_eq!(ids(&shown), ["claude_code", "gemini", "droid"]);
        assert_eq!(ids(&others), ["qwen"]);
        // Before this Mac's agents are known, nothing hides.
        assert!(split(&catalog, None, &snapshot).1.is_empty());
    }

    #[test]
    fn lines_say_the_state_there() {
        let snapshot = Snapshot::default();
        let ready = provider("claude_code", json!("Healthy"), true);
        assert_eq!(
            line(&ready, &snapshot, 2),
            Line::Ready("Pronto · 2 contas".into())
        );
        assert_eq!(line(&ready, &snapshot, 1), Line::Ready("Pronto".into()));
        assert_eq!(
            line(&provider("x", missing(), true), &snapshot, 0),
            Line::Off("Não instalado".into())
        );
        let mut installing = Snapshot::default();
        installing.agents.insert("x".into(), Step::Waiting);
        assert_eq!(
            line(&provider("x", missing(), true), &installing, 0),
            Line::Running("Instalando…".into())
        );
    }
}
