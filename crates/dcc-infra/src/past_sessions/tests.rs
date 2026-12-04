use std::io::Write;

use serde_json::json;

use super::*;

fn log_file(dir: &Path, name: &str, lines: &[serde_json::Value]) -> PathBuf {
    let path = dir.join(name);
    let mut file = std::fs::File::create(&path).unwrap();
    for line in lines {
        writeln!(file, "{}", serde_json::to_string(line).unwrap()).unwrap();
    }
    path
}

fn person(text: &str, at: &str) -> serde_json::Value {
    json!({ "type": "user", "sessionId": "s1", "cwd": "/p/shop", "entrypoint": "claude-desktop",
        "promptSource": "sdk", "timestamp": at, "message": { "role": "user", "content": text } })
}

fn answer(text: &str) -> serde_json::Value {
    json!({ "type": "assistant", "sessionId": "s1",
        "message": { "role": "assistant", "content": [
            { "type": "thinking", "thinking": "hm" }, { "type": "text", "text": text } ] } })
}

#[test]
fn a_claude_session_keeps_what_the_person_typed_and_the_last_answer() {
    let dir = tempfile::tempdir().unwrap();
    let path = log_file(
        dir.path(),
        "s1.jsonl",
        &[
            json!({ "type": "api-request", "huge": "x" }),
            person("Cap the discount at 50%", "2026-11-01T10:00:00Z"),
            answer("Looking."),
            json!({ "type": "user", "sessionId": "s1", "toolUseResult": {},
                "message": { "role": "user", "content": [ { "type": "tool_result", "content": "ok" } ] } }),
            answer("Capped in src/cart.ts."),
            json!({ "type": "user", "sessionId": "s1", "promptSource": "system",
                "message": { "role": "user", "content": "<task-notification>done</task-notification>" } }),
            json!({ "type": "user", "sessionId": "s1", "isSidechain": true,
                "message": { "role": "user", "content": "subagent brief" } }),
            person(
                "<command-name>/clear</command-name>",
                "2026-11-01T10:05:00Z",
            ),
            person("And the tests?", "2026-11-01T10:06:00Z"),
        ],
    );
    let log = claude::read(&path).unwrap();
    assert_eq!(log.session_id, "s1");
    assert_eq!(log.cwd, "/p/shop");
    assert_eq!(log.entrypoint, "claude-desktop");
    assert_eq!(
        log.turns,
        vec![
            PastTurn {
                prompt: "Cap the discount at 50%".into(),
                response: Some("Capped in src/cart.ts.".into()),
                at: Some("2026-11-01T10:00:00Z".into()),
            },
            PastTurn {
                prompt: "And the tests?".into(),
                response: None,
                at: Some("2026-11-01T10:06:00Z".into()),
            },
        ]
    );
}

#[test]
fn a_codex_rollout_says_who_ran_it_and_keeps_the_persons_turns() {
    let dir = tempfile::tempdir().unwrap();
    let message = |role: &str, kind: &str, text: &str| {
        json!({ "type": "response_item", "timestamp": "2026-11-02T09:00:00Z",
            "payload": { "type": "message", "role": role, "content": [ { "type": kind, "text": text } ] } })
    };
    let path = log_file(
        dir.path(),
        "rollout.jsonl",
        &[
            json!({ "type": "session_meta", "payload": { "id": "r1", "cwd": "/p/shop/api",
                "originator": "codex-tui", "source": "cli" } }),
            message(
                "user",
                "input_text",
                "<environment_context><cwd>/p/shop</cwd></environment_context>",
            ),
            message(
                "user",
                "input_text",
                "# AGENTS.md instructions for /p/shop\n...",
            ),
            message("user", "input_text", "Why does the build fail?"),
            message("assistant", "output_text", "Checking the logs."),
            json!({ "type": "event_msg", "payload": { "type": "task_complete",
                "last_agent_message": "A missing env var: set API_URL." } }),
        ],
    );
    let meta = codex::meta(&path).unwrap();
    assert_eq!(
        (meta.originator.as_str(), meta.source.as_str()),
        ("codex-tui", "cli")
    );
    assert!(!meta.spawned);
    let log = codex::read(&path, meta).unwrap();
    assert_eq!(log.session_id, "r1");
    assert_eq!(log.turns.len(), 1);
    assert_eq!(log.turns[0].prompt, "Why does the build fail?");
    assert_eq!(
        log.turns[0].response.as_deref(),
        Some("A missing env var: set API_URL.")
    );

    let subagent = log_file(
        dir.path(),
        "sub.jsonl",
        &[
            json!({ "type": "session_meta", "payload": { "id": "r2", "cwd": "/p/shop",
            "originator": "codex-tui", "source": { "subagent": { "parent": "r1" } } } }),
        ],
    );
    assert!(codex::meta(&subagent).unwrap().spawned);
}

#[test]
fn claude_names_a_folders_sessions_after_its_path() {
    assert_eq!(
        claude_folder_name("/Users/me/projetos/DevCommandCenter/.claude/worktrees/b1"),
        "-Users-me-projetos-DevCommandCenter--claude-worktrees-b1"
    );
    assert!(under("/p/shop/api", "/p/shop"));
    assert!(under("/p/shop", "/p/shop"));
    assert!(!under("/p/shopping", "/p/shop"));
}
