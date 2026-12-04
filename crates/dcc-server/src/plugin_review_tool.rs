//! `dcc_review_changes`: DCC's reviewer as a tool of `dcc mcp`. The backend
//! runs the review (`http_api::plugin_review`); this names the folder and
//! hands the written review back.

use std::path::Path;

use serde_json::{json, Value};

use crate::plugin_memory_tools::Post;

pub const REVIEW_TOOL: &str = "dcc_review_changes";

pub fn definition() -> Value {
    json!({
        "name": REVIEW_TOOL,
        "description": "Ask Dev Command Center's reviewer for a second opinion on your changes before you call the work done: a separate, read-only review of the changes not committed yet (or, with `base`, of everything since that branch), with the project's rules and the reviewer's notes for this project. It opens with the line that decides (it can go in, it needs changes, or it cannot be decided yet) and lists findings by severity with file and line. Fix the critical and major findings; minor ones are the person's call. It takes a few minutes.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "base": {
                    "type": "string",
                    "description": "A branch or commit to review everything since (for example `main`), committed or not. Leave it out to review only what is not committed."
                },
                "path": {
                    "type": "string",
                    "description": "The folder you work in, when it is not the session's (absolute, or relative to it)."
                }
            },
            "additionalProperties": false
        },
        "annotations": { "readOnlyHint": true }
    })
}

/// The tool's text, and whether it is an error.
pub fn call(arguments: &Value, folder: &Path, post: Post<'_>) -> (String, bool) {
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let mut body = json!({ "folder": folder.to_string_lossy() });
    if let Some(base) = arguments
        .get("base")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|base| !base.is_empty())
    {
        body["base"] = json!(base);
    }
    match post("/api/v1/plugin/review", &body) {
        Ok(answer) => (review_text(&answer), false),
        Err(error) => (error, true),
    }
}

fn review_text(answer: &Value) -> String {
    let review = answer["review"].as_str().unwrap_or("").trim();
    if answer["files"].as_u64().unwrap_or(0) == 0 {
        return review.to_string();
    }
    let reviewer = answer["reviewer"].as_str().unwrap_or("DCC's reviewer");
    let runs_on = [answer["provider"].as_str(), answer["model"].as_str()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "Review by {reviewer} ({runs_on}) of {} ({} files):\n\n{review}",
        answer["scope"].as_str().unwrap_or("the changes"),
        answer["files"]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn it_sends_the_folder_and_base_and_frames_the_review() {
        let dir = tempfile::tempdir().unwrap();
        let sent = RefCell::new(Value::Null);
        let post = |path: &str, body: &Value| {
            assert_eq!(path, "/api/v1/plugin/review");
            *sent.borrow_mut() = body.clone();
            Ok(json!({
                "review": "It needs changes: 1 problem blocks.",
                "reviewer": "Revisor",
                "provider": "claude_code",
                "model": "claude-opus-5-5",
                "scope": "the changes since `main` (from abc), committed or not",
                "files": 2
            }))
        };
        let (text, error) = call(&json!({ "base": " main " }), dir.path(), &post);
        assert!(!error);
        assert!(
            text.starts_with(
                "Review by Revisor (claude_code, claude-opus-5-5) of the changes since `main`"
            ),
            "{text}"
        );
        assert!(
            text.ends_with("It needs changes: 1 problem blocks."),
            "{text}"
        );
        let sent = sent.borrow();
        assert_eq!(sent["base"], "main");
        assert!(sent["folder"].as_str().unwrap().starts_with('/'));
    }

    #[test]
    fn nothing_to_review_and_errors_pass_through() {
        let dir = tempfile::tempdir().unwrap();
        let empty = |_: &str, _: &Value| {
            Ok(
                json!({ "review": "Nothing to review: no changes not committed yet in /x.", "files": 0 }),
            )
        };
        let (text, error) = call(&json!({}), dir.path(), &empty);
        assert!(!error && text.starts_with("Nothing to review"), "{text}");
        let down = |_: &str, _: &Value| {
            Err("DCC answered 503: provider claude_code is disabled".to_string())
        };
        let (text, error) = call(&json!({}), dir.path(), &down);
        assert!(error && text.contains("disabled"));
    }
}
