//! `dcc_status`: what DCC is doing in the folder a host opened, for the
//! person to see it works: the project, the engine and its backend, the
//! memory (and the import of earlier conversations), the rules and what DCC
//! did there lately (`plugin_activity`). Read only; it starts nothing.

use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use dcc_core::domain::project_decisions::{in_force, DECISIONS_DIR};
use dcc_core::domain::project_rules::check_sentence;
use serde_json::{json, Value};

use crate::plugin_activity as activity;
use crate::plugin_rules::{check_folder, report as rules_report};

pub const STATUS_TOOL: &str = "dcc_status";
/// What the counts look back over.
const DAYS: i64 = 7;
const LATEST: usize = 8;

pub fn definition() -> Value {
    json!({
        "name": STATUS_TOOL,
        "description": "What Dev Command Center (DCC) is doing in this project: the project it is, the engine and whether DCC's backend runs, the memory and the import of earlier conversations, the project rules and how the changes not committed stand, and the team's decisions, and what DCC did here lately (memory brought to prompts, turns kept, turns sent back for a rule, reviews). Use it when the person asks whether DCC works or what it did.",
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
    })
}

pub fn call(folder: &Path, db_path: &Path, state_dir: &Path) -> String {
    let backend = crate::http_config::HttpConfig::load()
        .ok()
        .filter(|config| config.enabled)
        .map(|config| (config.port, crate::host::api_answers_on(config.port)));
    let project = crate::plugin_project::folder_project(folder, db_path).project_id;
    let import = activity::read_json(&activity::import_mark_path(&project));
    status(folder, db_path, state_dir, backend, import, Utc::now())
}

fn status(
    folder: &Path,
    db_path: &Path,
    state_dir: &Path,
    backend: Option<(u16, bool)>,
    import: Option<Value>,
    now: DateTime<Utc>,
) -> String {
    let check = check_folder(folder, db_path);
    let rules = crate::plugin_rules::folder_rules(folder, db_path).rules;
    let project = &check.project;
    let mut out = vec![format!(
        "Project `{}` ({}), checkout {}.",
        project.project_id,
        if project.registered {
            "known to the DCC app"
        } else {
            "not opened in the DCC app; this is the id it would get"
        },
        check.checkout
    )];
    out.push(format!(
        "Engine {}. DCC's backend: {}.",
        env!("CARGO_PKG_VERSION"),
        match backend {
            Some((port, true)) =>
                format!("answering on port {port} (the DCC app or the plugin's own server)"),
            Some((_, false)) => "not running now; the next session or prompt starts it".to_string(),
            None => "turned off in ~/.dcc/http-config.json".to_string(),
        }
    ));
    out.push(format!("Memory: {}.", import_line(import.as_ref())));

    out.push(String::new());
    if rules.is_empty() {
        out.push("Rules: none yet (`/dcc:regra` adds one).".into());
    } else {
        out.push(format!("Rules ({}):", rules.len()));
        for rule in &rules {
            let check = check_sentence(rule).unwrap_or_else(|| "an instruction, no check".into());
            out.push(format!("- \"{}\": {check}.", rule.title));
        }
        out.push(rules_report(&check));
    }
    out.push(String::new());
    out.push(decisions_line(folder, db_path));

    out.push(String::new());
    let done = activity::read(state_dir, &project.project_id);
    let since = now - Duration::days(DAYS);
    let recent: Vec<&Value> = done
        .iter()
        .filter(|line| at(line).is_some_and(|at| at >= since))
        .collect();
    if recent.is_empty() {
        out.push(format!(
            "What DCC did here in the last {DAYS} days: nothing yet."
        ));
        return out.join("\n");
    }
    let count = |kind: &str| recent.iter().filter(|line| line["kind"] == kind).count();
    out.push(format!("What DCC did here in the last {DAYS} days:"));
    for (kind, said) in [
        (
            activity::MEMORY_BROUGHT,
            "prompts got notes from the memory",
        ),
        (activity::TURN_KEPT, "turns kept in the memory"),
        (activity::RULE_RETURNED, "turns sent back to meet a rule"),
        (
            activity::RULE_TOLD,
            "times the person was told a rule was still not met",
        ),
        (activity::REVIEWED, "reviews"),
        (activity::REMEMBERED, "notes kept on request"),
        (activity::RULE_ADDED, "rules added"),
        (activity::DECISION_ADDED, "team decisions written"),
    ] {
        let n = count(kind);
        if n > 0 {
            out.push(format!("- {n} {said}"));
        }
    }
    out.push("Latest:".into());
    for line in recent.iter().rev().take(LATEST) {
        let when = at(line)
            .map(|at| at.format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or_default();
        let detail = line["detail"].as_str().unwrap_or("");
        out.push(format!(
            "- {when} {}: {detail}",
            line["kind"].as_str().unwrap_or("")
        ));
    }
    out.join("\n")
}

/// The team's decisions: how many hold, and the newest.
fn decisions_line(folder: &Path, db_path: &Path) -> String {
    let all = crate::plugin_decision_add::folder_decisions(folder, db_path).decisions;
    let current = in_force(&all);
    let Some(newest) = current.first() else {
        return "Team decisions: none yet (`/dcc:decisao` writes one with you).".into();
    };
    let replaced = all.len() - current.len();
    let history = if replaced > 0 {
        format!(", {replaced} replaced kept as history")
    } else {
        String::new()
    };
    format!(
        "Team decisions: {} in force{history}, in `{DECISIONS_DIR}/`; newest \"{}\"{}. Sessions get the list when they start, and the memory brings each one to prompts on its subject.",
        current.len(),
        newest.title,
        if newest.date.is_empty() { String::new() } else { format!(" ({})", newest.date) },
    )
}

fn import_line(mark: Option<&Value>) -> String {
    let Some(mark) = mark else {
        return "earlier Claude Code and Codex conversations not imported yet (the first session with DCC's backend up does it)".into();
    };
    match mark["state"].as_str() {
        Some("done") => format!(
            "earlier conversations imported ({} sessions, {} turns, {})",
            mark["sessions"],
            mark["turns"],
            mark["finishedAt"].as_str().unwrap_or("")
        ),
        Some("running") => "importing earlier conversations now".into(),
        _ => format!(
            "the import of earlier conversations failed ({}); the next session tries again",
            mark["error"].as_str().unwrap_or("unknown error")
        ),
    }
}

fn at(line: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(line["at"].as_str()?)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_the_rules_the_memory_and_what_dcc_did() {
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .unwrap();
        let rules = dir.path().join(".devcommandcenter/rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("tests.md"),
            "---\ntitle: Tests\nwhen-changed: src/**\nrequires-changed: tests/\n---\n\nTest it.\n",
        )
        .unwrap();
        let db = dir.path().join("none.sqlite");
        let state = dir.path().join("turns");
        let project = check_folder(dir.path(), &db).project.project_id;
        activity::record(&state, &project, activity::RULE_RETURNED, "s1", "Tests");
        activity::record(
            &state,
            &project,
            activity::TURN_KEPT,
            "s1",
            "cap the discount",
        );

        let text = status(
            dir.path(),
            &db,
            &state,
            Some((9876, true)),
            Some(
                json!({ "state": "done", "sessions": 3, "turns": 40, "finishedAt": "2026-12-04" }),
            ),
            Utc::now(),
        );
        assert!(text.contains("answering on port 9876"), "{text}");
        assert!(text.contains("3 sessions, 40 turns"), "{text}");
        assert!(text.contains("\"Tests\": when `src/**` changes"), "{text}");
        assert!(text.contains("1 turns sent back to meet a rule"), "{text}");
        assert!(text.contains("1 turns kept in the memory"), "{text}");
        assert!(text.contains("Team decisions: none yet"), "{text}");

        let later = status(
            dir.path(),
            &db,
            &state,
            Some((9876, false)),
            None,
            Utc::now() + Duration::days(8),
        );
        assert!(
            later.contains("nothing yet") && later.contains("not imported yet"),
            "{later}"
        );

        let decisions = dir.path().join(".devcommandcenter/decisions");
        std::fs::create_dir_all(&decisions).unwrap();
        std::fs::write(
            decisions.join("reais.md"),
            "---\ntitle: Reais\ndate: 2026-10-01\n---\nReais.\n",
        )
        .unwrap();
        std::fs::write(
            decisions.join("centavos.md"),
            "---\ntitle: Centavos\ndate: 2026-12-04\nreplaces: reais\n---\nCentavos.\n",
        )
        .unwrap();
        let text = status(dir.path(), &db, &state, None, None, Utc::now());
        assert!(
            text.contains("1 in force, 1 replaced kept as history")
                && text.contains("newest \"Centavos\" (2026-12-04)"),
            "{text}"
        );
    }
}
