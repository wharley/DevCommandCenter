//! The line the person sees the first time the plugin runs in a project:
//! that DCC is on there and what it found (the memory's import, the rules,
//! the team's decisions), so a new install shows it works without asking.
//! Once per project on this machine (`welcomed/`), never again.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::plugin_activity::safe_name;

fn mark(state_dir: &Path, project_id: &str) -> PathBuf {
    state_dir
        .join("welcomed")
        .join(format!("{}.json", safe_name(project_id)))
}

/// What the project has, as the session start found it.
pub struct Found<'a> {
    pub project_id: &'a str,
    /// The backend's answer to the import, when it was asked.
    pub import: Option<&'a Value>,
    pub rules: usize,
    pub checked_rules: usize,
    pub decisions: usize,
}

/// The line, the first time for this project; `None` after that. The mark
/// is written here, so a session that fails later is not welcomed twice.
pub fn once(state_dir: &Path, found: &Found<'_>) -> Option<String> {
    let mark = mark(state_dir, found.project_id);
    if mark.exists() {
        return None;
    }
    std::fs::create_dir_all(mark.parent()?).ok()?;
    std::fs::write(&mark, chrono::Utc::now().to_rfc3339()).ok()?;
    Some(line(found))
}

fn line(found: &Found<'_>) -> String {
    let mut parts = Vec::new();
    if let Some(memory) = found.import.and_then(memory_part) {
        parts.push(memory);
    }
    parts.push(match (found.rules, found.checked_rules) {
        (0, _) => "nenhuma regra ainda (`/dcc:regra` cria uma)".to_string(),
        (1, 1) => "1 regra, conferida no fim de cada turno".to_string(),
        (1, _) => "1 regra".to_string(),
        (n, 0) => format!("{n} regras"),
        (n, 1) => format!("{n} regras, 1 conferida no fim de cada turno"),
        (n, c) if c == n => format!("{n} regras, conferidas no fim de cada turno"),
        (n, c) => format!("{n} regras, {c} conferidas no fim de cada turno"),
    });
    match found.decisions {
        0 => {}
        1 => parts.push("1 decisão do time".into()),
        n => parts.push(format!("{n} decisões do time")),
    }
    format!(
        "DCC ligado em `{}`: {}. `/dcc:status` mostra o resto.",
        found.project_id,
        parts.join(", ")
    )
}

/// The memory's part, from the import's answer: started now, or done before.
fn memory_part(import: &Value) -> Option<String> {
    if import["started"] == true {
        return Some("trazendo suas conversas antigas daqui para a memória".into());
    }
    let done = &import["import"];
    if done["state"] != "done" {
        return None;
    }
    Some(match done["sessions"].as_u64().unwrap_or(0) {
        0 => "nenhuma conversa antiga daqui para a memória".into(),
        1 => "1 conversa antiga na memória".into(),
        n => format!("{n} conversas antigas na memória"),
    })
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
    fn it_says_what_dcc_found_once_per_project() {
        let dir = tempfile::tempdir().unwrap();
        let started = json!({ "started": true });
        let first = once(dir.path(), &found(Some(&started), 2, 1, 3)).unwrap();
        assert_eq!(
            first,
            "DCC ligado em `shop`: trazendo suas conversas antigas daqui para a memória, 2 regras, 1 conferida no fim de cada turno, 3 decisões do time. `/dcc:status` mostra o resto."
        );
        assert!(once(dir.path(), &found(Some(&started), 2, 1, 3)).is_none());
    }

    #[test]
    fn it_reads_a_finished_import_and_offers_a_first_rule() {
        let done = json!({ "started": false, "import": { "state": "done", "sessions": 172 } });
        assert_eq!(
            line(&found(Some(&done), 0, 0, 0)),
            "DCC ligado em `shop`: 172 conversas antigas na memória, nenhuma regra ainda (`/dcc:regra` cria uma). `/dcc:status` mostra o resto."
        );
        assert_eq!(
            line(&found(None, 1, 1, 1)),
            "DCC ligado em `shop`: 1 regra, conferida no fim de cada turno, 1 decisão do time. `/dcc:status` mostra o resto."
        );
    }
}
