//! A Codex rollout (`sessions/<y>/<m>/<d>/rollout-*.jsonl`). Its first line,
//! `session_meta`, says where it ran and who started it. A turn starts at a
//! `user` message the person typed (Codex also sends its context and the
//! project's instructions as `user` messages) and its answer is the turn's
//! `task_complete.last_agent_message`, else its last `assistant` message.

use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::Value;

use super::{typed_by_person, Log, PastTurn};

pub(super) struct Meta {
    pub session_id: String,
    pub cwd: String,
    pub originator: String,
    pub source: String,
    /// Run by another agent (a subagent's thread).
    pub spawned: bool,
}

pub(super) fn meta(path: &Path) -> Option<Meta> {
    let file = std::fs::File::open(path).ok()?;
    let mut first = String::new();
    BufReader::new(file).read_line(&mut first).ok()?;
    let entry: Value = serde_json::from_str(&first).ok()?;
    if entry["type"] != "session_meta" {
        return None;
    }
    let payload = &entry["payload"];
    let source = &payload["source"];
    Some(Meta {
        session_id: text(payload, "id"),
        cwd: text(payload, "cwd"),
        originator: text(payload, "originator"),
        source: source.as_str().unwrap_or("").to_string(),
        spawned: (!source.is_string() && !source.is_null())
            || payload["thread_source"] == "subagent",
    })
}

pub(super) fn read(path: &Path, meta: Meta) -> Option<Log> {
    let file = std::fs::File::open(path).ok()?;
    let mut turns: Vec<PastTurn> = Vec::new();
    for line in BufReader::new(file).lines().skip(1) {
        let Ok(line) = line else {
            break;
        };
        let wanted = line.contains(r#""role":"user""#)
            || line.contains(r#""role":"assistant""#)
            || line.contains(r#""task_complete""#);
        if !wanted {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let payload = &entry["payload"];
        match (entry["type"].as_str(), payload["type"].as_str()) {
            (Some("response_item"), Some("message")) => {
                let said = said(&payload["content"]);
                match payload["role"].as_str() {
                    Some("user") if typed_by_person(&said) => turns.push(PastTurn {
                        prompt: said.trim().to_string(),
                        response: None,
                        at: entry["timestamp"].as_str().map(str::to_string),
                    }),
                    Some("assistant") if !said.is_empty() => {
                        if let Some(turn) = turns.last_mut() {
                            turn.response = Some(said);
                        }
                    }
                    _ => {}
                }
            }
            (Some("event_msg"), Some("task_complete")) => {
                let last = payload["last_agent_message"].as_str().map(str::trim);
                if let (Some(turn), Some(last)) = (turns.last_mut(), last) {
                    if !last.is_empty() {
                        turn.response = Some(last.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    Some(Log {
        session_id: meta.session_id,
        cwd: meta.cwd,
        entrypoint: meta.originator,
        turns,
    })
}

fn said(content: &Value) -> String {
    content
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|block| {
                    matches!(block["type"].as_str(), Some("input_text" | "output_text"))
                })
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").to_string()
}
