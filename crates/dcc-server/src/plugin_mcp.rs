//! `dcc mcp`: the MCP server the DCC plugin gives Claude Code and Codex, over
//! stdio (one JSON-RPC message per line). Every tool works on a folder: the
//! one the agent names, else the session's (`CLAUDE_PROJECT_DIR` when the
//! host sets it, else where the host started this process).

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::plugin_activity as activity;
use crate::plugin_backend::Backend;
use crate::{
    plugin_decision_add, plugin_memory_tools, plugin_review_tool, plugin_rules, plugin_rules_add,
    plugin_status_tool,
};

pub const RULES_CHECK_TOOL: &str = "dcc_rules_check";
const DEFAULT_PROTOCOL: &str = "2025-06-18";

pub struct McpContext {
    pub db_path: PathBuf,
    /// Where the hooks keep their state, and the project's activity.
    pub state_dir: PathBuf,
    /// The session's folder, for a call that names none.
    pub folder: PathBuf,
    /// The host, as the memory's notes name it.
    pub agent: String,
    /// DCC's backend, found (or started) on the first tool that needs it.
    backend: Mutex<Option<Backend>>,
}

impl McpContext {
    pub fn from_environment() -> Self {
        // DCC_PROJECT_DIR: a host with no variable of its own (Cursor,
        // Gemini CLI, VS Code) names the project in the server's settings.
        let folder = ["DCC_PROJECT_DIR", "CLAUDE_PROJECT_DIR"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .find(|path| path.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let agent = if std::env::var_os("CLAUDE_PROJECT_DIR").is_some() {
            "claude-code"
        } else if std::env::var_os("CODEX_HOME").is_some() {
            "codex"
        } else {
            "dcc-plugin"
        };
        Self {
            db_path: crate::plugin_project::default_db_path(),
            state_dir: crate::plugin_turns::state_dir(),
            folder,
            agent: agent.to_string(),
            backend: Mutex::new(None),
        }
    }

    /// A request to DCC's backend, connecting on the first one.
    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let mut backend = self.backend.lock().map_err(|_| "DCC's connection broke")?;
        if backend.is_none() {
            *backend = Some(Backend::connect()?);
        }
        backend.as_ref().expect("connected").post(path, body)
    }

    /// Keeps what a tool did for `dcc_status`.
    fn note(&self, folder: &Path, kind: &str, detail: &str) {
        let project = crate::plugin_project::folder_project(folder, &self.db_path).project_id;
        activity::record(&self.state_dir, &project, kind, "", detail);
    }

    fn folder_of(&self, arguments: &Value) -> PathBuf {
        match arguments.get("path").and_then(Value::as_str).map(str::trim) {
            Some(path) if !path.is_empty() => self.folder.join(path),
            _ => self.folder.clone(),
        }
    }
}

pub fn serve(context: &McpContext) -> Result<(), String> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = handle_line(&line, context) {
            writeln!(stdout, "{response}").map_err(|error| error.to_string())?;
            stdout.flush().map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// The answer to one line: a request, a notification or a batch of them.
pub fn handle_line(line: &str, context: &McpContext) -> Option<Value> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Array(batch)) => {
            let answers: Vec<Value> = batch
                .iter()
                .filter_map(|message| handle(message, context))
                .collect();
            (!answers.is_empty()).then_some(Value::Array(answers))
        }
        Ok(message) => handle(&message, context),
        Err(error) => Some(rpc_error(
            Value::Null,
            -32700,
            &format!("parse error: {error}"),
        )),
    }
}

fn handle(message: &Value, context: &McpContext) -> Option<Value> {
    // A notification (no id) gets no answer.
    let id = message.get("id")?.clone();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_PROTOCOL),
            "serverInfo": { "name": "dcc", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "tools": {} },
            "instructions": format!(
                "Dev Command Center for the folder you work in: its project rules (check and add), the team's decisions, the project's memory, DCC's reviewer and what DCC did here. Its tools use {} unless you pass `path`: pass the project's folder when you work somewhere else.",
                context.folder.display()
            ),
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => call(&params, context),
        _ => {
            return Some(rpc_error(
                id,
                -32601,
                &format!("method not found: {method}"),
            ))
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn tools() -> Vec<Value> {
    let mut tools = vec![json!({
        "name": RULES_CHECK_TOOL,
        "description": "Check this project's rules (`.devcommandcenter/rules/`) against the changes not committed yet, the same check Dev Command Center runs when a turn ends: rules like \"a change to src/** needs a test changed too\". Run it before you say the work is done; it reports which rules are not met and what each asks.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "The folder you work in, when it is not the session's (absolute, or relative to it)."
                }
            },
            "additionalProperties": false
        },
        "annotations": { "readOnlyHint": true }
    })];
    tools.push(plugin_rules_add::definition());
    tools.push(plugin_decision_add::definition());
    tools.push(plugin_status_tool::definition());
    tools.extend(plugin_memory_tools::definitions());
    tools.push(plugin_review_tool::definition());
    tools
}

fn call(params: &Value, context: &McpContext) -> Value {
    let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
    match params.get("name").and_then(Value::as_str).unwrap_or("") {
        RULES_CHECK_TOOL => {
            let folder = context.folder_of(&arguments);
            if !folder.is_dir() {
                return tool_text(&format!("{} is not a folder.", folder.display()), true);
            }
            let check = plugin_rules::check_folder(&folder, &context.db_path);
            tool_text(&plugin_rules::report(&check), false)
        }
        plugin_rules_add::RULES_ADD_TOOL => {
            let folder = context.folder_of(&arguments);
            if !folder.is_dir() {
                return tool_text(&format!("{} is not a folder.", folder.display()), true);
            }
            let (text, is_error) = plugin_rules_add::call(&arguments, &folder, &context.db_path);
            if !is_error {
                let title = arguments["title"].as_str().unwrap_or("");
                context.note(&folder, activity::RULE_ADDED, title);
            }
            tool_text(&text, is_error)
        }
        plugin_decision_add::DECISION_ADD_TOOL => {
            let folder = context.folder_of(&arguments);
            if !folder.is_dir() {
                return tool_text(&format!("{} is not a folder.", folder.display()), true);
            }
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            let post = |path: &str, body: &Value| context.post(path, body);
            let (text, is_error) =
                plugin_decision_add::call(&arguments, &folder, &context.db_path, &today, &post);
            if !is_error {
                let title = arguments["title"].as_str().unwrap_or("");
                context.note(&folder, activity::DECISION_ADDED, title);
            }
            tool_text(&text, is_error)
        }
        plugin_status_tool::STATUS_TOOL => {
            let folder = context.folder_of(&arguments);
            if !folder.is_dir() {
                return tool_text(&format!("{} is not a folder.", folder.display()), true);
            }
            let text = plugin_status_tool::call(&folder, &context.db_path, &context.state_dir);
            tool_text(&text, false)
        }
        name if plugin_memory_tools::is_memory_tool(name) => {
            let folder = context.folder_of(&arguments);
            let post = |path: &str, body: &Value| context.post(path, body);
            let (text, is_error) = plugin_memory_tools::call(
                name,
                &arguments,
                &folder,
                &context.db_path,
                &context.agent,
                &post,
            );
            if !is_error && name == plugin_memory_tools::REMEMBER_TOOL {
                let note: String = arguments["note"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(80)
                    .collect();
                context.note(&folder, activity::REMEMBERED, &note);
            }
            tool_text(&text, is_error)
        }
        plugin_review_tool::REVIEW_TOOL => {
            let folder = context.folder_of(&arguments);
            if !folder.is_dir() {
                return tool_text(&format!("{} is not a folder.", folder.display()), true);
            }
            let post = |path: &str, body: &Value| context.post(path, body);
            let (text, is_error) = plugin_review_tool::call(&arguments, &folder, &post);
            if !is_error {
                let first = text
                    .lines()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or("");
                context.note(&folder, activity::REVIEWED, first);
            }
            tool_text(&text, is_error)
        }
        other => tool_text(&format!("Unknown tool `{other}`."), true),
    }
}

fn tool_text(text: &str, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The folder a tool reads, for tests and callers that hold a path.
pub fn context_for(folder: &Path, db_path: &Path) -> McpContext {
    McpContext {
        db_path: db_path.to_path_buf(),
        state_dir: db_path.with_file_name("plugin-turns"),
        folder: folder.to_path_buf(),
        agent: "dcc-plugin".to_string(),
        backend: Mutex::new(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> (tempfile::TempDir, McpContext) {
        let dir = tempfile::tempdir().unwrap();
        let context = context_for(dir.path(), &dir.path().join("none.sqlite"));
        (dir, context)
    }

    fn ask(context: &McpContext, line: &str) -> Value {
        handle_line(line, context).expect("an answer")
    }

    #[test]
    fn it_introduces_itself_in_the_hosts_protocol() {
        let (_dir, context) = context();
        let answer = ask(
            &context,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        );
        assert_eq!(answer["id"], 1);
        assert_eq!(answer["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(answer["result"]["serverInfo"]["name"], "dcc");
    }

    #[test]
    fn notifications_get_no_answer_and_bad_lines_a_parse_error() {
        let (_dir, context) = context();
        assert!(handle_line(
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &context
        )
        .is_none());
        assert_eq!(ask(&context, "{nope")["error"]["code"], -32700);
        assert_eq!(
            ask(
                &context,
                r#"{"jsonrpc":"2.0","id":"x","method":"resources/list"}"#
            )["error"]["code"],
            -32601
        );
    }

    #[test]
    fn the_rules_check_is_listed_and_answers() {
        let (dir, context) = context();
        let list = ask(
            &context,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        );
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        assert_eq!(
            names,
            vec![
                RULES_CHECK_TOOL,
                plugin_rules_add::RULES_ADD_TOOL,
                plugin_decision_add::DECISION_ADD_TOOL,
                plugin_status_tool::STATUS_TOOL,
                plugin_memory_tools::RECALL_TOOL,
                plugin_memory_tools::REMEMBER_TOOL,
                plugin_review_tool::REVIEW_TOOL
            ]
        );

        let answer = ask(
            &context,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"dcc_rules_check","arguments":{}}}"#,
        );
        assert_eq!(answer["result"]["isError"], false);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("No project rule"), "{text}");

        let missing = ask(
            &context,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"dcc_rules_check","arguments":{"path":"nowhere"}}}"#,
        );
        assert_eq!(missing["result"]["isError"], true);
        drop(dir);
    }

    #[test]
    fn an_unknown_tool_is_a_tool_error() {
        let (_dir, context) = context();
        let answer = ask(
            &context,
            r#"[{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"daemon_status"}}]"#,
        );
        assert_eq!(answer[0]["result"]["isError"], true);
    }
}
