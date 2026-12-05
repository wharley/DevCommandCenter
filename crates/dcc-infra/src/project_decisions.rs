//! A checkout's team decisions on disk (`dcc_core::domain::project_decisions`):
//! one file each in `.devcommandcenter/decisions/`, and their pages in the
//! project's memory (`ai_memory_pages`), so a prompt about their subject
//! brings them back in DCC's tasks and in the plugin alike.

use std::fs;
use std::path::{Path, PathBuf};

use dcc_core::domain::project_decisions::{
    self, content_key, in_force, page_body, page_path, ProjectDecision, DECISIONS_DIR,
};
use dcc_core::domain::project_rules::slug;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::ai_memory::{AiMemoryClient, AiMemoryConfig};

pub fn decisions_root(checkout: &str) -> PathBuf {
    Path::new(checkout).join(DECISIONS_DIR)
}

fn decision_path(checkout: &str, name: &str) -> PathBuf {
    decisions_root(checkout).join(format!("{name}.md"))
}

/// Every decision in the checkout, by file name.
pub fn load_decisions(checkout: &str) -> Vec<ProjectDecision> {
    let Ok(entries) = fs::read_dir(decisions_root(checkout)) else {
        return Vec::new();
    };
    let mut decisions: Vec<ProjectDecision> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_string();
            let raw = fs::read_to_string(&path).ok()?;
            Some(project_decisions::parse(&name, &raw))
        })
        .collect();
    decisions.sort_by(|left, right| left.name.cmp(&right.name));
    decisions
}

/// Where a checkout's decisions are read from: its own when it has them,
/// else the project's folder (decisions written there and not committed yet
/// reach its worktrees too), as with the rules.
pub fn decisions_source<'a>(checkout: &'a str, project_root: &'a str) -> &'a str {
    if decisions_root(checkout).is_dir() || project_root.trim().is_empty() {
        checkout
    } else {
        project_root
    }
}

/// Saves a new decision as a file named after its title, numbered when the
/// name is taken. Returns the name it was saved under.
pub fn save_decision(checkout: &str, mut decision: ProjectDecision) -> Result<String, String> {
    decision.title = decision.title.trim().to_string();
    if decision.title.is_empty() {
        return Err("a decision needs a title".into());
    }
    let base = slug(&decision.title);
    let mut name = base.clone();
    let mut n = 2;
    while decision_path(checkout, &name).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    decision.name = name.clone();
    let root = decisions_root(checkout);
    fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    fs::write(
        decision_path(checkout, &name),
        project_decisions::render(&decision),
    )
    .map_err(|e| format!("write decision: {e}"))?;
    Ok(name)
}

/// What the project's memory gets for `decisions`: `(path, body)` of each
/// page to write (the decisions in force) and the paths to delete (the
/// replaced ones, which history keeps in Git).
pub fn memory_pages(decisions: &[ProjectDecision]) -> (Vec<(String, String)>, Vec<String>) {
    let current = in_force(decisions);
    let writes = current
        .iter()
        .map(|decision| (page_path(decision), page_body(decision)))
        .collect();
    let deletes = decisions
        .iter()
        .filter(|decision| !current.iter().any(|kept| kept.name == decision.name))
        .map(page_path)
        .collect();
    (writes, deletes)
}

/// What was last put in each project's memory, so the same decisions are
/// written once per run of DCC, not on every session or turn.
fn sent() -> &'static Mutex<HashMap<String, String>> {
    static SENT: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    SENT.get_or_init(Default::default)
}

/// Puts the decisions read from `source` in the project's memory as pages.
/// Returns how many pages were written; none when nothing changed since the
/// last time. Nothing to send is not an error.
pub async fn remember_decisions(config: AiMemoryConfig, source: &str) -> Result<usize, String> {
    let decisions = load_decisions(source);
    if decisions.is_empty() {
        return Ok(0);
    }
    let (writes, deletes) = memory_pages(&decisions);
    let key = content_key(&format!("{writes:?}{deletes:?}"));
    let project = config.project.clone();
    if sent()
        .lock()
        .ok()
        .and_then(|sent| sent.get(&project).cloned())
        == Some(key.clone())
    {
        return Ok(0);
    }
    let client = AiMemoryClient::new(config).map_err(|error| error.to_string())?;
    for (path, body) in &writes {
        client
            .write_page(path, body, "decision", true)
            .await
            .map_err(|error| error.to_string())?;
    }
    for path in &deletes {
        client
            .delete_page(path)
            .await
            .map_err(|error| error.to_string())?;
    }
    if let Ok(mut sent) = sent().lock() {
        sent.insert(project, key);
    }
    Ok(writes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_is_saved_under_a_free_name_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let decision = ProjectDecision {
            title: "  Preços em centavos ".into(),
            date: "2026-12-04".into(),
            body: "Sempre centavos.".into(),
            ..ProjectDecision::default()
        };
        assert_eq!(
            save_decision(root, decision.clone()).unwrap(),
            "precos-em-centavos"
        );
        assert_eq!(
            save_decision(root, decision).unwrap(),
            "precos-em-centavos-2"
        );
        let loaded = load_decisions(root);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].title, "Preços em centavos");
        assert_eq!(loaded[0].body, "Sempre centavos.");
        assert!(save_decision(root, ProjectDecision::default()).is_err());
    }

    #[test]
    fn the_source_is_the_checkout_once_it_has_decisions() {
        let task = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let (task, project) = (
            task.path().to_str().unwrap(),
            project.path().to_str().unwrap(),
        );
        assert_eq!(decisions_source(task, project), project);
        fs::create_dir_all(decisions_root(task)).unwrap();
        assert_eq!(decisions_source(task, project), task);
        assert_eq!(decisions_source(task, ""), task);
    }

    #[test]
    fn the_memory_gets_a_page_per_decision_in_force_and_loses_the_replaced() {
        let old = ProjectDecision {
            name: "reais".into(),
            title: "Reais".into(),
            body: "Reais.".into(),
            ..ProjectDecision::default()
        };
        let new = ProjectDecision {
            name: "centavos".into(),
            title: "Centavos".into(),
            replaces: Some("reais".into()),
            body: "Centavos.".into(),
            ..ProjectDecision::default()
        };
        let (writes, deletes) = memory_pages(&[old, new]);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].0, "decisions/centavos.md");
        assert!(writes[0].1.starts_with("# Centavos\n"));
        assert_eq!(deletes, vec!["decisions/reais.md".to_string()]);
        assert_eq!(memory_pages(&[]), (vec![], vec![]));
    }
}
