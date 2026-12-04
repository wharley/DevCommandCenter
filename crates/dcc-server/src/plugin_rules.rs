//! The project rules' check for a folder a host opened (`dcc_rules_check`
//! and the host's end-of-turn hook, `plugin_hooks`): the same check DCC runs
//! when a task's turn ends (`dcc_core::domain::project_rules_check`), with no
//! model. The tool has no turn, so what starts a check and what meets it are
//! both everything not committed; the hook passes what its turn changed
//! (`plugin_turns`).

use std::path::Path;

use dcc_core::domain::folder_project::FolderProject;
use dcc_core::domain::project_rules::ProjectRule;
use dcc_core::domain::project_rules_check::{unmet_in, RuleMiss};

use crate::plugin_project::{folder_project, git_toplevel};

pub struct RulesCheck {
    pub project: FolderProject,
    /// The checkout the changes were read from.
    pub checkout: String,
    /// Rules with a check ("when X changes, Y must change too").
    pub checked_rules: usize,
    pub misses: Vec<RuleMiss>,
}

/// A folder's project, its checkout and the project's rules.
pub struct FolderRules {
    pub project: FolderProject,
    pub checkout: String,
    pub rules: Vec<ProjectRule>,
}

pub fn folder_rules(cwd: &Path, db_path: &Path) -> FolderRules {
    let project = folder_project(cwd, db_path);
    let checkout = git_toplevel(cwd).unwrap_or_else(|| project.root_path.clone());
    let source = dcc_infra::project_rules::rules_source(&checkout, &project.root_path);
    let rules = dcc_infra::project_rules::load_rules(source);
    FolderRules {
        project,
        checkout,
        rules,
    }
}

pub fn check_folder(cwd: &Path, db_path: &Path) -> RulesCheck {
    check_with(cwd, db_path, |checkout| {
        let present = uncommitted(checkout);
        (present.clone(), present)
    })
}

/// The check with what started it and what is there to meet it, `(touched,
/// present)`, read from the checkout only when a rule has a check.
pub fn check_with(
    cwd: &Path,
    db_path: &Path,
    changes: impl FnOnce(&str) -> (Vec<String>, Vec<String>),
) -> RulesCheck {
    let FolderRules {
        project,
        checkout,
        rules,
    } = folder_rules(cwd, db_path);
    let checked_rules = rules.iter().filter(|rule| rule.has_check()).count();
    let misses = if checked_rules == 0 {
        Vec::new()
    } else {
        let (touched, present) = changes(&checkout);
        unmet_in(&rules, &touched, &present)
    };
    RulesCheck {
        project,
        checkout,
        checked_rules,
        misses,
    }
}

/// Every path not committed in the checkout: staged, unstaged and new.
pub(crate) fn uncommitted(checkout: &str) -> Vec<String> {
    let Ok(status) = dcc_infra::workspace_git::read_rail_git_status(checkout) else {
        return Vec::new();
    };
    status
        .staged
        .iter()
        .chain(status.unstaged.iter())
        .map(|entry| entry.path.clone())
        .collect()
}

/// What the agent reads back from `dcc_rules_check`.
pub fn report(check: &RulesCheck) -> String {
    if check.checked_rules == 0 {
        return format!(
            "No project rule with a check in {} (`.devcommandcenter/rules/`). Nothing to do.",
            check.checkout
        );
    }
    if check.misses.is_empty() {
        return format!(
            "All {} checked project rules are met by the changes not committed in {}.",
            check.checked_rules, check.checkout
        );
    }
    let mut lines = vec![format!(
        "{} of {} checked project rules not met by the changes not committed in {}:",
        check.misses.len(),
        check.checked_rules,
        check.checkout
    )];
    for miss in &check.misses {
        lines.push(String::new());
        lines.push(format!("- \"{}\": {}.", miss.title, miss.check));
        lines.push(format!(
            "  Changed: {}; nothing it requires changed.",
            miss.files
                .iter()
                .map(|file| format!("`{file}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        if !miss.body.is_empty() {
            lines.push(format!("  The rule: {}", miss.body.replace('\n', "\n  ")));
        }
    }
    lines.push(String::new());
    lines.push(
        "Do what each rule asks (for tests: write them for what changed, and run them), or say in one line why it does not apply to this change."
            .to_string(),
    );
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .expect("git");
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn project_with_tests_rule() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap().join("shop");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        write(
            &root,
            ".devcommandcenter/rules/testes.md",
            "---\ntitle: Testes junto\nwhen-changed: src/**\nrequires-changed: **/*.test.*\n---\nToda mudança vem com teste.\n",
        );
        write(&root, "src/cart.ts", "export const a = 1;\n");
        git(&root, &["add", "."]);
        git(
            &root,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "-m",
                "init",
            ],
        );
        (dir, root)
    }

    #[test]
    fn code_without_its_test_misses_the_rule() {
        let (dir, root) = project_with_tests_rule();
        write(&root, "src/cart.ts", "export const a = 2;\n");
        let check = check_folder(&root.join("src"), &dir.path().join("none.sqlite"));
        assert_eq!(check.checked_rules, 1);
        assert_eq!(check.misses.len(), 1);
        assert_eq!(check.misses[0].files, vec!["src/cart.ts".to_string()]);
        let text = report(&check);
        assert!(text.contains("\"Testes junto\""), "{text}");
        assert!(text.contains("`src/cart.ts`"), "{text}");
        assert!(text.contains("Toda mudança vem com teste."), "{text}");
    }

    #[test]
    fn a_new_test_file_meets_it() {
        let (dir, root) = project_with_tests_rule();
        write(&root, "src/cart.ts", "export const a = 2;\n");
        write(&root, "src/cart.test.ts", "test('a', () => {});\n");
        let check = check_folder(&root, &dir.path().join("none.sqlite"));
        assert!(check.misses.is_empty());
        assert!(report(&check).starts_with("All 1 checked"));
    }

    #[test]
    fn a_project_without_rules_has_nothing_to_check() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        git(&root, &["init", "-q"]);
        write(&root, "a.txt", "x");
        let check = check_folder(&root, &root.join("none.sqlite"));
        assert_eq!(check.checked_rules, 0);
        assert!(report(&check).starts_with("No project rule"));
    }
}
