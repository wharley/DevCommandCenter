//! ai-memory's wiki pages, for what DCC keeps as one current text rather
//! than as a stream of notes: writing a page again replaces it, and a page
//! can be deleted. A search (`AiMemoryClient::query`) finds pages too.

use serde_json::{json, Value};

use crate::ai_memory::{AiMemoryClient, AiMemoryError};

impl AiMemoryClient {
    /// Writes (or replaces) the page at `path` in this client's project.
    pub async fn write_page(
        &self,
        path: &str,
        body: &str,
        kind: &str,
        pinned: bool,
    ) -> Result<(), AiMemoryError> {
        self.call_tool(
            "memory_write_page",
            json!({ "path": path, "body": body, "kind": kind, "pinned": pinned }),
        )
        .await
        .map(|_| ())
    }

    /// Deletes the page at `path`; one already gone is not an error.
    pub async fn delete_page(&self, path: &str) -> Result<(), AiMemoryError> {
        self.call_tool("memory_delete_page", json!({ "path": path }))
            .await
            .map(|_| ())
    }

    /// One of ai-memory's tools, scoped to this client's workspace and
    /// project; its result, or why it failed.
    pub(crate) async fn call_tool(
        &self,
        name: &str,
        mut arguments: Value,
    ) -> Result<Value, AiMemoryError> {
        arguments["workspace"] = json!(self.config().workspace);
        arguments["project"] = json!(self.config().project);
        let response = self
            .request_builder(reqwest::Method::POST, self.endpoint("/mcp")?)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments },
            }))
            .send()
            .await
            .map_err(|error| AiMemoryError::Request(error.to_string()))?;
        let value: Value = self.decode_http(response).await?;
        tool_result(value)
    }
}

fn tool_result(value: Value) -> Result<Value, AiMemoryError> {
    if let Some(error) = value.get("error") {
        let message = error["message"].as_str().unwrap_or("MCP call failed");
        return Err(AiMemoryError::Response(format!("MCP error: {message}")));
    }
    let result = value.get("result").cloned().unwrap_or(Value::Null);
    if result["isError"] == true {
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or("tool error");
        return Err(AiMemoryError::Response(text.chars().take(500).collect()));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_error_is_an_error_and_a_result_is_not() {
        assert!(tool_result(json!({ "error": { "message": "nope" } })).is_err());
        let failed = json!({ "result": { "isError": true, "content": [{ "type": "text", "text": "bad path" }] } });
        assert!(tool_result(failed)
            .unwrap_err()
            .to_string()
            .contains("bad path"));
        let ok = json!({ "result": { "content": [{ "type": "text", "text": "{}" }] } });
        assert!(tool_result(ok).is_ok());
    }
}
