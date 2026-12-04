//! A Claude Code session log (`projects/<folder>/<session>.jsonl`): one JSON
//! object per line. A turn starts at a `user` line the person typed and its
//! answer is the last `assistant` text before the next one. Subagents
//! (`isSidechain`), tool results, the host's own lines (`isMeta`,
//! `promptSource: "system"`) and summaries of a compacted conversation are
//! not the person's.

use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::Value;

use super::{typed_by_person, Log, PastTurn};

pub(super) fn read(path: &Path) -> Option<Log> {
    let file = std::fs::File::open(path).ok()?;
    let mut log = Log {
        session_id: String::new(),
        cwd: String::new(),
        entrypoint: String::new(),
        turns: Vec::new(),
    };
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else {
            break;
        };
        // Most lines are requests and attachments, some of them large.
        let user = line.contains(r#""type":"user""#);
        if !user && !line.contains(r#""type":"assistant""#) {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if log.session_id.is_empty() {
            log.session_id = text(&entry, "sessionId");
        }
        if log.cwd.is_empty() {
            log.cwd = text(&entry, "cwd");
        }
        if log.entrypoint.is_empty() {
            log.entrypoint = text(&entry, "entrypoint");
        }
        if entry["isSidechain"].as_bool() == Some(true) {
            continue;
        }
        match entry["type"].as_str() {
            Some("user") => {
                if let Some(prompt) = prompt_of(&entry) {
                    log.turns.push(PastTurn {
                        prompt,
                        response: None,
                        at: entry["timestamp"].as_str().map(str::to_string),
                    });
                }
            }
            Some("assistant") => {
                let answer = blocks_text(&entry["message"]["content"]);
                if let (Some(turn), false) = (log.turns.last_mut(), answer.is_empty()) {
                    turn.response = Some(answer);
                }
            }
            _ => {}
        }
    }
    (!log.session_id.is_empty()).then_some(log)
}

fn prompt_of(entry: &Value) -> Option<String> {
    if entry["isMeta"].as_bool() == Some(true)
        || entry["isCompactSummary"].as_bool() == Some(true)
        || entry["promptSource"].as_str() == Some("system")
    {
        return None;
    }
    let content = &entry["message"]["content"];
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) if blocks.iter().all(|block| block["type"] == "text") => {
            blocks_text(content)
        }
        _ => return None,
    };
    typed_by_person(&text).then(|| text.trim().to_string())
}

fn blocks_text(content: &Value) -> String {
    content
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}

fn text(entry: &Value, key: &str) -> String {
    entry[key].as_str().unwrap_or("").to_string()
}
