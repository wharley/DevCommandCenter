//! "Sempre permitir" on an approval card: a connector's tool the vendor
//! marks read-only is allowed from then on (its tool policy, the same one
//! Settings › Connectors sets). A tool that writes is allowed only this
//! once — writing always asks. The tool comes as the provider names it,
//! `mcp__<server>__<tool>`, the server being the connector's name in this
//! conversation (`wire_server_name`).

use std::collections::HashSet;
use std::path::Path;

use dcc_core::domain::mcp::{McpDefinition, McpToolPolicyDecision};
use dcc_core::domain::mcp_server_name::{connector_server_name, server_name_of_wire};
use dcc_core::ports::McpRepo;
use dcc_infra::mcp_db::SqliteMcpRepo;

use super::mcp_commands::{set_tool_policy_in, SetMcpToolPolicyInput};

/// `mcp__dcc-slack-4f2a91c7__list_channels` → (`dcc-slack`, `list_channels`).
pub fn connector_tool(tool_name: &str) -> Option<(&str, &str)> {
    let (server, tool) = tool_name.strip_prefix("mcp__")?.split_once("__")?;
    (server.starts_with("dcc-") && !tool.is_empty()).then_some((server_name_of_wire(server), tool))
}

/// The connector called `server`. Two connectors with the same name cannot
/// be told apart here, so neither is remembered.
fn connector_named<'a>(
    definitions: &'a [McpDefinition],
    server: &str,
) -> Option<&'a McpDefinition> {
    let none = HashSet::new();
    let mut named = definitions
        .iter()
        .filter(|definition| connector_server_name(&definition.display_name, &none) == server);
    let found = named.next()?;
    named.next().is_none().then_some(found)
}

/// Whether the tool was read-only and is now always allowed.
pub async fn remember_read_only_allow(db_path: &Path, tool_name: &str) -> Result<bool, String> {
    let Some((server, tool)) = connector_tool(tool_name) else {
        return Ok(false);
    };
    let repo = SqliteMcpRepo::open(db_path).map_err(|error| error.to_string())?;
    let definitions = repo
        .list_mcp_definitions()
        .await
        .map_err(|error| error.to_string())?;
    let Some(definition) = connector_named(&definitions, server) else {
        return Ok(false);
    };
    let read_only = repo
        .list_mcp_connection_checks()
        .await
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|check| check.definition_id == definition.id)
        .and_then(|check| check.tools.into_iter().find(|found| found.name == tool))
        .is_some_and(|found| found.annotations.read_only_hint == Some(true));
    if !read_only {
        return Ok(false);
    }
    set_tool_policy_in(
        &repo,
        SetMcpToolPolicyInput {
            definition_id: definition.id.clone(),
            tool_name: tool.to_string(),
            decision: McpToolPolicyDecision::Allow,
        },
    )
    .await
    .map(|_| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connectors_tool_is_read_from_the_providers_name() {
        assert_eq!(
            connector_tool("mcp__dcc-slack__list_channels"),
            Some(("dcc-slack", "list_channels"))
        );
        assert_eq!(
            connector_tool("mcp__dcc-slack-4f2a91c7__list_channels"),
            Some(("dcc-slack", "list_channels"))
        );
        assert_eq!(
            connector_tool("mcp__dcc-browser-webview__dcc_browser_click"),
            Some(("dcc-browser-webview", "dcc_browser_click"))
        );
        assert_eq!(connector_tool("Bash"), None);
        assert_eq!(connector_tool("mcp__other__x"), None);
    }

    /// With the name the provider really gets: compared with the connector's
    /// bare name, the choice was never saved.
    #[tokio::test]
    async fn a_read_only_tool_is_remembered_under_the_sessions_name() {
        use dcc_core::domain::mcp::{
            McpConnectionCheck, McpConnectionState, McpDefinitionId, McpDefinitionOwnership,
            McpToolAnnotations, McpToolSummary, McpTransport, McpTrust, McpTrustDecision,
            McpTrustFingerprint,
        };
        use dcc_core::domain::mcp_server_name::wire_server_name;
        use dcc_core::domain::session::SessionId;

        let temp = tempfile::tempdir().expect("root");
        let db_path = temp.path().join("sessions.sqlite");
        let repo = SqliteMcpRepo::open(&db_path).expect("repo");
        let at = "2026-12-14T00:00:00Z".to_string();
        let id = McpDefinitionId("mcp-slack".to_string());
        let mut definition = McpDefinition {
            id: id.clone(),
            display_name: "Slack".to_string(),
            transport: McpTransport::Http {
                url: "https://slack.example.com/mcp".to_string(),
            },
            secret_refs: Vec::new(),
            enabled: true,
            ownership: McpDefinitionOwnership::DccManaged,
            trust: McpTrust {
                current_fingerprint: McpTrustFingerprint("0".repeat(64)),
                decision: McpTrustDecision::Untrusted,
            },
            created_at: at.clone(),
            updated_at: at.clone(),
        };
        definition.synchronize_trust_fingerprint();
        repo.save_mcp_definition(&definition)
            .await
            .expect("definition");
        let tool = |name: &str, read_only: bool| McpToolSummary {
            name: name.to_string(),
            annotations: McpToolAnnotations {
                read_only_hint: Some(read_only),
                ..Default::default()
            },
        };
        repo.save_mcp_connection_check(&McpConnectionCheck {
            definition_id: id.clone(),
            state: McpConnectionState::Connected,
            tools: vec![tool("list_channels", true), tool("send_message", false)],
            message: None,
            checked_at: at,
        })
        .await
        .expect("check");

        let server = wire_server_name("dcc-slack", &id, &SessionId("session-a".to_string()));
        let read = format!("mcp__{server}__list_channels");
        assert_eq!(remember_read_only_allow(&db_path, &read).await, Ok(true));
        let write = format!("mcp__{server}__send_message");
        assert_eq!(remember_read_only_allow(&db_path, &write).await, Ok(false));

        let policies = repo
            .list_mcp_tool_policies(Some(&id))
            .await
            .expect("policies");
        assert_eq!(policies.len(), 1);
        assert_eq!(policies[0].tool_name, "list_channels");
        assert_eq!(policies[0].decision, McpToolPolicyDecision::Allow);
    }
}
