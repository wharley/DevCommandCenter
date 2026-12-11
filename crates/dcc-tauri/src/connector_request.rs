//! One request to a connector with no model: a short MCP session through
//! the connector gateway — initialize, ask, close — with the agent's own
//! access applied. A proposed reply the person sends goes this way
//! (`reply_send`), and so does the engine's `/api/v1/mcp/request`.

use dcc_core::domain::mcp::McpDefinitionId;
use serde_json::{json, Value};

use crate::connector_gateway::{ConnectorCall, ConnectorGateway, ConnectorResponse};

const PROTOCOL_VERSION: &str = "2025-11-25";

fn json_body(response: ConnectorResponse) -> Result<(Option<String>, Value), String> {
    match response {
        ConnectorResponse::Json { session_id, body } => Ok((session_id, body)),
        ConnectorResponse::Accepted { session_id } => Ok((session_id, Value::Null)),
        ConnectorResponse::SessionExpired => Err("the connector ended the session".to_string()),
    }
}

fn rpc_error(body: &Value) -> Option<String> {
    body.get("error")
        .map(|error| {
            error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the connector refused the call")
                .to_string()
        })
        .or_else(|| {
            (body.pointer("/result/isError") == Some(&Value::Bool(true))).then(|| {
                body.pointer("/result/content/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or("the tool failed")
                    .to_string()
            })
        })
}

/// One call of `tool` on the connector, in a session of its own.
pub(crate) async fn call_once(
    gateway: &ConnectorGateway,
    connector: &McpDefinitionId,
    tool: &str,
    arguments: Value,
    access: dcc_core::domain::agent_access::AccessLevel,
) -> Result<Value, String> {
    request_once(
        gateway,
        connector,
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
        access,
    )
    .await
}

/// One request of the connector (`tools/call`, `tools/list`), in a session
/// of its own: initialize, ask, close. Its result comes back. Also what the
/// engine's `/api/v1/mcp/request` runs for a client.
pub async fn request_once(
    gateway: &ConnectorGateway,
    connector: &McpDefinitionId,
    method: &str,
    params: Value,
    access: dcc_core::domain::agent_access::AccessLevel,
) -> Result<Value, String> {
    let call = |session_id: Option<String>, protocol: Option<String>, body: Value| ConnectorCall {
        session_id,
        protocol_version: protocol,
        body,
    };
    let initialize = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "dcc-connector-request", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    let (session, body) = json_body(
        gateway
            .handle_with_access(connector, call(None, None, initialize), access)
            .await,
    )?;
    if let Some(error) = rpc_error(&body) {
        return Err(error);
    }
    let protocol = body
        .pointer("/result/protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(PROTOCOL_VERSION)
        .to_string();
    let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let _ = gateway
        .handle_with_access(
            connector,
            call(session.clone(), Some(protocol.clone()), initialized),
            access,
        )
        .await;
    let request = json!({
        "jsonrpc": "2.0", "id": 2, "method": method, "params": params
    });
    let answer = json_body(
        gateway
            .handle_with_access(
                connector,
                call(session.clone(), Some(protocol), request),
                access,
            )
            .await,
    );
    if let Some(session) = &session {
        gateway.close(connector, session).await;
    }
    let (_, body) = answer?;
    if let Some(error) = rpc_error(&body) {
        return Err(error);
    }
    Ok(body.get("result").cloned().unwrap_or(Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_call_reads_as_its_message() {
        assert_eq!(
            rpc_error(&json!({"error": {"message": "nope"}})).as_deref(),
            Some("nope")
        );
        assert_eq!(
            rpc_error(&json!({"result": {"isError": true, "content": [{"text": "bad query"}]}}))
                .as_deref(),
            Some("bad query")
        );
        assert_eq!(rpc_error(&json!({"result": {"content": []}})), None);
    }
}
