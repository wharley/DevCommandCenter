//! What a connector's MCP server is called inside a provider. Agents that
//! load tools on demand choose from the names alone
//! (`mcp__dcc-sentry-4f2a91c7__search_issues`), so the name says which
//! connector it is.
//!
//! It also stays the same for the whole conversation: a resumed agent still
//! finds the tools it loaded before DCC restarted. The tag at its end comes
//! from the DCC session, so a server written in a repository's own MCP
//! config cannot take a connector's name, and with it its tool policies.

use std::collections::HashSet;

use sha2::{Digest, Sha256};

use super::{mcp::McpDefinitionId, session::SessionId};

const PREFIX: &str = "dcc-";
/// DCC's own server (`browser_mcp_bridge`); no connector may be called it.
pub const DCC_OWN_SERVER_NAME: &str = "dcc-browser-webview";
/// Providers limit the whole `mcp__<server>__<tool>` name.
const MAX_SLUG_CHARS: usize = 25;
const TAG_CHARS: usize = 8;

/// `ClickUp` → `dcc-clickup`; `dcc-clickup-2` when that one is taken.
pub fn connector_server_name(display_name: &str, taken: &HashSet<String>) -> String {
    let mut slug = String::new();
    for character in display_name.chars() {
        if slug.len() == MAX_SLUG_CHARS {
            break;
        }
        let character = character.to_ascii_lowercase();
        if character.is_ascii_alphanumeric() {
            slug.push(character);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = match slug.trim_end_matches('-') {
        "" => "connector",
        slug => slug,
    };
    let base = match format!("{PREFIX}{slug}") {
        base if base == DCC_OWN_SERVER_NAME => format!("{PREFIX}connector"),
        base => base,
    };
    if !taken.contains(&base) {
        return base;
    }
    (2..)
        .map(|suffix| format!("{base}-{suffix}"))
        .find(|candidate| !taken.contains(candidate))
        .expect("an unused suffix exists")
}

/// The name the provider sees: `dcc-clickup` → `dcc-clickup-4f2a91c7`.
pub fn wire_server_name(
    server_name: &str,
    definition_id: &McpDefinitionId,
    session_id: &SessionId,
) -> String {
    let digest = Sha256::new()
        .chain_update(b"dcc-mcp-wire-name\0")
        .chain_update(session_id.0.as_bytes())
        .chain_update(b"\0")
        .chain_update(definition_id.0.as_bytes())
        .finalize();
    let tag = digest[..TAG_CHARS / 2]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{server_name}-{tag}")
}

/// `dcc-clickup-4f2a91c7` → `dcc-clickup`. A name with no tag is returned
/// as it is.
pub fn server_name_of_wire(wire_name: &str) -> &str {
    match wire_name.rsplit_once('-') {
        Some((server_name, tag))
            if server_name.starts_with(PREFIX)
                && tag.len() == TAG_CHARS
                && tag
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')) =>
        {
            server_name
        }
        _ => wire_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(server: &str, definition: &str, session: &str) -> String {
        wire_server_name(
            server,
            &McpDefinitionId(definition.to_string()),
            &SessionId(session.to_string()),
        )
    }

    #[test]
    fn connector_names_are_readable_and_unique() {
        let mut taken = HashSet::new();
        assert_eq!(connector_server_name("ClickUp", &taken), "dcc-clickup");
        assert_eq!(
            connector_server_name("Jira & Confluence (Atlassian)", &taken),
            "dcc-jira-confluence-atlassian"
        );
        assert_eq!(connector_server_name("   ", &taken), "dcc-connector");
        assert_eq!(
            connector_server_name("Browser Webview", &taken),
            "dcc-connector"
        );
        taken.insert("dcc-clickup".to_string());
        assert_eq!(connector_server_name("ClickUp", &taken), "dcc-clickup-2");
    }

    #[test]
    fn the_provider_name_says_which_connector_and_stays_for_the_conversation() {
        let first = wire("dcc-sentry", "mcp-1", "session-a");
        assert!(first.starts_with("dcc-sentry-"), "{first}");
        assert_eq!(first, wire("dcc-sentry", "mcp-1", "session-a"));
        assert_ne!(first, wire("dcc-sentry", "mcp-1", "session-b"));
        assert_ne!(first, wire("dcc-sentry", "mcp-2", "session-a"));
        assert_eq!(server_name_of_wire(&first), "dcc-sentry");
    }

    #[test]
    fn a_long_connector_name_stays_short_for_the_provider() {
        let name = connector_server_name(&"a b".repeat(80), &HashSet::new());
        assert!(wire(&name, "mcp-1", "session-a").len() <= 38, "{name}");
    }

    #[test]
    fn a_name_without_a_tag_is_kept() {
        for name in ["dcc-slack", "dcc-jira-confluence", "github", "deadbeef"] {
            assert_eq!(server_name_of_wire(name), name);
        }
    }
}
