//! A checkout's project rules on disk (`dcc_core::domain::project_rules`):
//! one file each in `.devcommandcenter/rules/`, and the managed block DCC
//! keeps in the instruction file every CLI always reads, so each provider
//! gets them on every turn — `CLAUDE.md` (Claude), `AGENTS.md` (Codex,
//! Cursor, Grok, Droid) and `GEMINI.md` (Gemini). A `CLAUDE.md` or
//! `GEMINI.md` that imports `AGENTS.md` gets no copy of its own. Writes run
//! where the caller serialises them with agent edits (the workspace's
//! mutation queue).

use std::fs;
use std::path::{Path, PathBuf};

use dcc_core::domain::project_rules::{
    self, ProjectRule, RULES_BLOCK_END, RULES_BLOCK_START, RULES_DIR,
};

use dcc_core::domain::project_testing;

use crate::project_testing::load_testing;
use crate::skills::upsert_marked_block;

/// The instruction files the block goes into; the last flag says whether
/// the file may import `AGENTS.md` instead.
const TARGETS: [(&str, bool); 3] = [
    ("AGENTS.md", false),
    ("CLAUDE.md", true),
    ("GEMINI.md", true),
];

pub fn rules_root(checkout: &str) -> PathBuf {
    Path::new(checkout).join(RULES_DIR)
}

fn rule_path(checkout: &str, name: &str) -> PathBuf {
    rules_root(checkout).join(format!("{name}.md"))
}

/// Every rule in the checkout, by file name.
pub fn load_rules(checkout: &str) -> Vec<ProjectRule> {
    let Ok(entries) = fs::read_dir(rules_root(checkout)) else {
        return Vec::new();
    };
    let mut rules: Vec<ProjectRule> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_string();
            let raw = fs::read_to_string(&path).ok()?;
            Some(project_rules::parse(&name, &raw))
        })
        .collect();
    rules.sort_by(|left, right| left.name.cmp(&right.name));
    rules
}

/// A new rule's file name: its title's slug, numbered when taken.
fn free_name(checkout: &str, title: &str) -> String {
    let base = project_rules::slug(title);
    let mut name = base.clone();
    let mut n = 2;
    while rule_path(checkout, &name).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

/// Saves `rule`: over its own file when it has a name (an edit), else as a
/// new file named after its title. Returns the name it was saved under.
pub fn save_rule(checkout: &str, mut rule: ProjectRule) -> Result<String, String> {
    rule.title = rule.title.trim().to_string();
    if rule.title.is_empty() {
        return Err("a rule needs a title".into());
    }
    let editing = !rule.name.is_empty();
    if editing && project_rules::slug(&rule.name) != rule.name {
        return Err(format!("invalid rule name '{}'", rule.name));
    }
    if !editing {
        rule.name = free_name(checkout, &rule.title);
    }
    let root = rules_root(checkout);
    fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    fs::write(
        rule_path(checkout, &rule.name),
        project_rules::render(&rule),
    )
    .map_err(|e| format!("write rule: {e}"))?;
    Ok(rule.name)
}

pub fn delete_rule(checkout: &str, name: &str) -> Result<(), String> {
    if project_rules::slug(name) != name {
        return Err(format!("invalid rule name '{name}'"));
    }
    let path = rule_path(checkout, name);
    if path.exists() {
        fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// The file brings in `AGENTS.md` with an `@` import (Claude, Gemini).
fn imports_agents_md(raw: &str) -> bool {
    raw.lines().any(|line| {
        let line = line.trim();
        line == "@AGENTS.md" || line == "@./AGENTS.md"
    })
}

/// Where a task's rules come from: its own checkout when it has them (a
/// worktree made after they were committed), else the project's folder
/// (rules saved there and not committed yet).
pub fn rules_source<'a>(checkout: &'a str, project_root: &'a str) -> &'a str {
    if rules_root(checkout).is_dir() || project_root.trim().is_empty() {
        checkout
    } else {
        project_root
    }
}

/// Rewrites the rules' block in every instruction file of the checkout: the
/// block where there are rules, removed where there are none. A file that
/// held nothing but the block goes with it.
pub fn compile_rules(checkout: &str) -> Result<(), String> {
    compile_rules_from(checkout, checkout, checkout)
}

/// `compile_rules` with the rules read from `source` (`rules_source`). The
/// instruction files are often git-ignored, so a new worktree comes without
/// them: DCC writes them before each turn. Only what differs is written.
/// How the project is tested (`testing`, `testing_source`) goes in the same
/// block, after the rules.
pub fn compile_rules_from(source: &str, testing: &str, checkout: &str) -> Result<(), String> {
    let rules = project_rules::render_block(&load_rules(source));
    let testing = project_testing::render_block(&load_testing(testing));
    let inner = [rules, testing]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    for (file, may_import) in TARGETS {
        let path = Path::new(checkout).join(file);
        let existing = fs::read_to_string(&path).unwrap_or_default();
        let wanted = if may_import && imports_agents_md(&existing) {
            ""
        } else {
            inner.as_str()
        };
        let next = upsert_marked_block(&existing, RULES_BLOCK_START, RULES_BLOCK_END, wanted);
        if next == existing {
            continue;
        }
        if next.trim().is_empty() {
            let _ = fs::remove_file(&path);
        } else {
            fs::write(&path, next).map_err(|e| format!("write {file}: {e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn rule(title: &str) -> ProjectRule {
        ProjectRule {
            title: title.into(),
            body: "Nunca travar.".into(),
            ..ProjectRule::default()
        }
    }

    fn read(dir: &tempfile::TempDir, file: &str) -> Option<String> {
        fs::read_to_string(dir.path().join(file)).ok()
    }

    #[test]
    fn rules_are_saved_listed_edited_and_deleted() {
        let dir = checkout();
        let root = dir.path().to_str().unwrap();
        let first = save_rule(root, rule("Checkout não trava")).unwrap();
        assert_eq!(first, "checkout-nao-trava");
        assert_eq!(
            save_rule(root, rule("Checkout não trava")).unwrap(),
            "checkout-nao-trava-2"
        );
        let mut edited = load_rules(root).remove(0);
        edited.body = "Mostrar 1x à vista.".into();
        assert_eq!(save_rule(root, edited).unwrap(), first);
        assert_eq!(load_rules(root)[0].body, "Mostrar 1x à vista.");
        delete_rule(root, "checkout-nao-trava-2").unwrap();
        assert_eq!(load_rules(root).len(), 1);
        assert!(save_rule(root, rule("  ")).is_err());
        assert!(delete_rule(root, "../x").is_err());
    }

    #[test]
    fn how_the_project_is_tested_goes_with_the_rules() {
        let dir = checkout();
        let root = dir.path().to_str().unwrap();
        let file = dir.path().join(project_testing::TESTING_FILE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "## Flow: Entrar\n\n1. Abrir /login.\n").unwrap();
        compile_rules(root).unwrap();
        let alone = read(&dir, "AGENTS.md").unwrap();
        assert!(alone.contains("dcc_test_start") && alone.contains("- Entrar"));
        save_rule(root, rule("Checkout não trava")).unwrap();
        compile_rules(root).unwrap();
        let both = read(&dir, "AGENTS.md").unwrap();
        assert!(both.contains("### Checkout não trava") && both.contains("- Entrar"));
        assert_eq!(both.matches(RULES_BLOCK_START).count(), 1);
    }

    #[test]
    fn a_new_worktree_gets_the_projects_rules() {
        let (project, worktree) = (checkout(), checkout());
        let (project_root, task_root) = (
            project.path().to_str().unwrap(),
            worktree.path().to_str().unwrap(),
        );
        save_rule(project_root, rule("Checkout não trava")).unwrap();
        let source = rules_source(task_root, project_root);
        assert_eq!(source, project_root, "the worktree has no rules yet");
        compile_rules_from(source, source, task_root).unwrap();
        assert!(read(&worktree, "CLAUDE.md")
            .unwrap()
            .contains("### Checkout não trava"));
        save_rule(task_root, rule("Própria")).unwrap();
        assert_eq!(rules_source(task_root, project_root), task_root);
        assert_eq!(rules_source(task_root, ""), task_root);
    }

    #[test]
    fn every_instruction_file_carries_the_rules_and_keeps_its_own_text() {
        let dir = checkout();
        let root = dir.path().to_str().unwrap();
        fs::write(
            dir.path().join("AGENTS.md"),
            "# Projeto\n\nTexto da pessoa.\n",
        )
        .unwrap();
        fs::write(dir.path().join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
        save_rule(root, rule("Checkout não trava")).unwrap();
        compile_rules(root).unwrap();
        let agents = read(&dir, "AGENTS.md").unwrap();
        assert!(agents.starts_with("# Projeto\n\nTexto da pessoa."));
        assert!(agents.contains(RULES_BLOCK_START) && agents.contains("### Checkout não trava"));
        assert_eq!(
            read(&dir, "CLAUDE.md").unwrap(),
            "@AGENTS.md\n",
            "it imports AGENTS.md"
        );
        assert!(read(&dir, "GEMINI.md").unwrap().contains("Nunca travar."));
        let once = read(&dir, "AGENTS.md");
        compile_rules(root).unwrap();
        assert_eq!(read(&dir, "AGENTS.md"), once, "idempotent");

        delete_rule(root, "checkout-nao-trava").unwrap();
        compile_rules(root).unwrap();
        assert_eq!(
            read(&dir, "AGENTS.md").unwrap(),
            "# Projeto\n\nTexto da pessoa.\n"
        );
        assert_eq!(read(&dir, "GEMINI.md"), None, "only the block was there");
    }
}
