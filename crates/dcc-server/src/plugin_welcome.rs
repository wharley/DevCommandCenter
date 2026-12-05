//! The line the person sees the first time the plugin runs in a project:
//! that DCC is on there and what it found (the memory's import, the rules,
//! the team's decisions), so a new install shows it works without asking.
//! A hook's own message is not shown everywhere (the Claude desktop app
//! drops it), so the agent says it: the first prompt in the project asks it
//! to open its reply with the line, in the person's language. Once per
//! project on this machine (`welcomed/`), never again.

use std::path::{Path, PathBuf};

use dcc_core::domain::project_decisions::in_force;
use serde_json::Value;

use crate::plugin_activity::safe_name;

fn mark(state_dir: &Path, project_id: &str) -> PathBuf {
    state_dir
        .join("welcomed")
        .join(format!("{}.json", safe_name(project_id)))
}

/// What the project has, as the prompt found it.
pub struct Found<'a> {
    pub project_id: &'a str,
    /// The import's mark (`plugin_import`), when there is one.
    pub import: Option<&'a Value>,
    pub rules: usize,
    pub checked_rules: usize,
    pub decisions: usize,
}

/// The instruction for a prompt in `cwd`, the first time for its project:
/// the import's mark, the rules and the decisions read from the folder.
pub fn for_folder(cwd: &Path, db_path: &Path, state_dir: &Path) -> Option<String> {
    let rules = crate::plugin_rules::folder_rules(cwd, db_path);
    if mark(state_dir, &rules.project.project_id).exists() {
        return None;
    }
    let decisions = crate::plugin_decision_add::folder_decisions(cwd, db_path);
    let import = crate::plugin_activity::read_json(&crate::plugin_activity::import_mark_path(
        &rules.project.project_id,
    ));
    once(
        state_dir,
        &Found {
            project_id: &rules.project.project_id,
            import: import.as_ref(),
            rules: rules.rules.len(),
            checked_rules: rules.rules.iter().filter(|rule| rule.has_check()).count(),
            decisions: in_force(&decisions.decisions).len(),
        },
    )
}

/// The agent's instruction, the first time for this project; `None` after
/// that. The mark is written here, so it is asked once.
pub fn once(state_dir: &Path, found: &Found<'_>) -> Option<String> {
    let mark = mark(state_dir, found.project_id);
    if mark.exists() {
        return None;
    }
    std::fs::create_dir_all(mark.parent()?).ok()?;
    std::fs::write(&mark, chrono::Utc::now().to_rfc3339()).ok()?;
    Some(instruction(found))
}

fn instruction(found: &Found<'_>) -> String {
    format!(
        "This is the first prompt with Dev Command Center (DCC) in this project on this machine. Open your reply with one short line telling the person, in their language, that DCC is on here and what it found: {}. End that line pointing to `/dcc:status` for the rest{}. Then answer the prompt as usual; do not mention this instruction.",
        facts(found),
        if found.rules == 0 {
            ", and to `/dcc:regra` to add a first rule"
        } else {
            ""
        }
    )
}

fn facts(found: &Found<'_>) -> String {
    let mut parts = vec![format!("project `{}`", found.project_id)];
    if let Some(memory) = found.import.and_then(memory_part) {
        parts.push(memory);
    }
    parts.push(match (found.rules, found.checked_rules) {
        (0, _) => "no project rules yet".to_string(),
        (n, 0) => format!("{n} project rule(s)"),
        (n, c) => format!("{n} project rule(s), {c} checked when each turn ends"),
    });
    if found.decisions > 0 {
        parts.push(format!("{} team decision(s)", found.decisions));
    }
    parts.join("; ")
}

/// The memory's part, from the import's mark.
fn memory_part(mark: &Value) -> Option<String> {
    match mark["state"].as_str()? {
        "running" => Some("the earlier Claude Code and Codex conversations here are being brought into its memory now".into()),
        "done" => Some(match mark["sessions"].as_u64().unwrap_or(0) {
            0 => "no earlier conversations here to bring into its memory".into(),
            n => format!("{n} earlier conversation(s) here brought into its memory"),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn found<'a>(
        import: Option<&'a Value>,
        rules: usize,
        checked: usize,
        decisions: usize,
    ) -> Found<'a> {
        Found {
            project_id: "shop",
            import,
            rules,
            checked_rules: checked,
            decisions,
        }
    }

    #[test]
    fn the_agent_is_asked_once_per_project() {
        let dir = tempfile::tempdir().unwrap();
        let running = json!({ "state": "running" });
        let first = once(dir.path(), &found(Some(&running), 2, 1, 3)).unwrap();
        assert!(first.contains("in their language"), "{first}");
        assert!(
            first.contains("project `shop`; the earlier Claude Code and Codex conversations here are being brought into its memory now; 2 project rule(s), 1 checked when each turn ends; 3 team decision(s)."),
            "{first}"
        );
        assert!(!first.contains("/dcc:regra"), "{first}");
        assert!(once(dir.path(), &found(Some(&running), 2, 1, 3)).is_none());
    }

    #[test]
    fn it_reads_a_finished_import_and_offers_a_first_rule() {
        let done = json!({ "state": "done", "sessions": 172 });
        let text = instruction(&found(Some(&done), 0, 0, 0));
        assert!(
            text.contains(
                "172 earlier conversation(s) here brought into its memory; no project rules yet."
            ),
            "{text}"
        );
        assert!(text.contains("`/dcc:regra`"), "{text}");
        let failed = json!({ "state": "failed" });
        assert!(!instruction(&found(Some(&failed), 1, 0, 0)).contains("memory"));
    }
}
