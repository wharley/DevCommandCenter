//! The project's skills (`.devcommandcenter/skills`, the Skills screen's
//! "Suas skills" and "Catálogo DCC") reach every provider on every turn, as
//! the rules do (`turn_rules`): before a turn starts, each one is written
//! again in the form its CLI reads (`dcc_infra::skills::compile_skills`):
//! `.claude/skills`, `.agents/skills`, `.grok/skills`, `.cursor/rules` and
//! the blocks in `AGENTS.md`/`GEMINI.md` the skill asks for. Those are often
//! git-ignored, so a new worktree, here or on a machine, came without them
//! since the desktop that compiled on opening a task left (3dd086d2). Only
//! what differs is written. The native targets cost the agent a skill's name
//! and description, its body loads when it is used; nothing new is put in
//! front of the agent that the person did not ask for on the skill.

use dcc_infra::skills::{compile_skills, manifest_path};

/// Where the skills are read from: the checkout's own, else the project's
/// folder (a skill saved there and not committed yet reaches its worktrees).
pub(crate) fn skills_source<'a>(checkout: &'a str, project_root: &'a str) -> &'a str {
    if manifest_path(checkout).is_file() || project_root.trim().is_empty() {
        checkout
    } else {
        project_root
    }
}

/// Writes the skills into the checkout. Blocking: call it off the runtime.
pub(crate) fn ensure_skills_in(checkout: &str, project_root: &str) -> Result<(), String> {
    compile_skills(skills_source(checkout, project_root), checkout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn skill(root: &std::path::Path, name: &str, targets: &[&str]) {
        let record: dcc_infra::skills::SkillRecord = serde_json::from_value(serde_json::json!({
            "name": name,
            "description": format!("Faz {name}."),
            "body": format!("Corpo de {name}."),
            "targetAgents": targets,
        }))
        .unwrap();
        dcc_infra::skills::save_skill(root.to_str().unwrap(), record).unwrap();
    }

    #[test]
    fn a_new_worktree_gets_the_projects_skills_in_each_providers_place() {
        let project = tempfile::tempdir().unwrap();
        let worktree = tempfile::tempdir().unwrap();
        skill(project.path(), "design", &["claude", "codex", "grok", "cursor"]);
        let (checkout, root) = (
            worktree.path().to_str().unwrap(),
            project.path().to_str().unwrap(),
        );
        ensure_skills_in(checkout, root).unwrap();
        for native in [".claude/skills", ".agents/skills", ".grok/skills"] {
            let body = fs::read_to_string(worktree.path().join(native).join("design/SKILL.md"))
                .unwrap_or_else(|_| panic!("{native} has the skill"));
            assert!(body.contains("Corpo de design."));
        }
        assert!(worktree.path().join(".cursor/rules/design.mdc").is_file());
        // Not asked for on the skill: nothing always-on in AGENTS.md or GEMINI.md.
        assert!(!worktree.path().join("AGENTS.md").exists());
        assert!(!worktree.path().join("GEMINI.md").exists());
    }

    #[test]
    fn the_checkouts_own_skills_win_and_none_leaves_it_as_it_was() {
        let project = tempfile::tempdir().unwrap();
        let worktree = tempfile::tempdir().unwrap();
        skill(project.path(), "old", &["claude"]);
        skill(worktree.path(), "new", &["claude"]);
        let (checkout, root) = (
            worktree.path().to_str().unwrap(),
            project.path().to_str().unwrap(),
        );
        assert_eq!(skills_source(checkout, root), checkout);
        ensure_skills_in(checkout, root).unwrap();
        assert!(worktree.path().join(".claude/skills/new/SKILL.md").is_file());
        assert!(!worktree.path().join(".claude/skills/old").exists());
        // A project without DCC skills: its own files stay untouched.
        let plain = tempfile::tempdir().unwrap();
        fs::create_dir_all(plain.path().join(".claude/skills/mine")).unwrap();
        let path = plain.path().to_str().unwrap();
        ensure_skills_in(path, path).unwrap();
        assert!(plain.path().join(".claude/skills/mine").is_dir());
    }
}
