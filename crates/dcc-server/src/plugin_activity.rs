//! What DCC's plugin did in a project, for `dcc_status` to tell the person:
//! the memory a prompt got, a turn sent back for a rule, a review. One line
//! of JSON per thing, one file per project, kept small: only the last ones
//! matter. Writing it never fails a hook or a tool.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Past this size the file keeps only its newer half.
const MAX_BYTES: u64 = 256 * 1024;

pub const MEMORY_BROUGHT: &str = "memory-brought";
pub const TURN_KEPT: &str = "turn-kept";
pub const RULE_RETURNED: &str = "rule-returned";
pub const RULE_TOLD: &str = "rule-told";
pub const REVIEWED: &str = "reviewed";
pub const REMEMBERED: &str = "remembered";
pub const RULE_ADDED: &str = "rule-added";
pub const DECISION_ADDED: &str = "decision-added";

/// A project id as a file name.
pub fn safe_name(project_id: &str) -> String {
    project_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect()
}

/// Where the earlier conversations' import keeps its mark
/// (`http_api::plugin_import`).
pub fn import_mark_path(project_id: &str) -> PathBuf {
    crate::daemon_client::default_app_data_dir()
        .join("plugin-imports")
        .join(format!("{}.json", safe_name(project_id)))
}

pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The activity lives next to the turns' pictures (`plugin_turns`).
fn file_of(state_dir: &Path, project_id: &str) -> PathBuf {
    state_dir
        .join("activity")
        .join(format!("{}.jsonl", safe_name(project_id)))
}

pub fn record(state_dir: &Path, project_id: &str, kind: &str, session: &str, detail: &str) {
    let path = file_of(state_dir, project_id);
    let line = json!({
        "at": chrono::Utc::now().to_rfc3339(),
        "kind": kind,
        "session": session,
        "detail": detail.chars().take(300).collect::<String>(),
    });
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
        })
        .and_then(|mut file| writeln!(file, "{line}"));
    if let Err(error) = written {
        eprintln!("[DCC] could not keep the plugin's activity: {error}");
        return;
    }
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        let lines = read_lines(&path);
        let kept = &lines[lines.len() / 2..];
        let _ = std::fs::write(&path, format!("{}\n", kept.join("\n")));
    }
}

/// The project's activity, oldest first.
pub fn read(state_dir: &Path, project_id: &str) -> Vec<Value> {
    read_lines(&file_of(state_dir, project_id))
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_what_happened_per_project_and_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        record(
            dir.path(),
            "shop/a",
            RULE_RETURNED,
            "s1",
            "Tests come with the code",
        );
        record(dir.path(), "other", TURN_KEPT, "s2", "");
        let shop = read(dir.path(), "shop/a");
        assert_eq!(shop.len(), 1);
        assert_eq!(shop[0]["kind"], RULE_RETURNED);
        assert_eq!(shop[0]["session"], "s1");

        let long = "x".repeat(300);
        for _ in 0..1_200 {
            record(dir.path(), "big", TURN_KEPT, "s", &long);
        }
        let big = read(dir.path(), "big");
        let bytes = std::fs::metadata(file_of(dir.path(), "big")).unwrap().len();
        assert!(
            bytes <= MAX_BYTES && big.len() > 300,
            "{bytes} {}",
            big.len()
        );
    }
}
