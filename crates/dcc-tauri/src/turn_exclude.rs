//! What DCC writes into a checkout for the agents before a turn (the skills'
//! copies, `turn_skills`, and the rules' instruction files, `turn_rules`)
//! stays out of the task's changes: each such path git would show as new
//! goes to the repository's local `info/exclude`, shared by its worktrees
//! and never committed. A file git already tracks keeps showing what
//! changed, and an instruction file with the person's own text is theirs to
//! commit, so neither is hidden. One `git ls-files` a turn, and only when
//! there is something DCC wrote.

use std::fs;
use std::path::{Path, PathBuf};

use dcc_core::domain::project_rules::{RULES_BLOCK_END, RULES_BLOCK_START};
use dcc_core::domain::project_testing::TESTING_DRAFT_FILE;
use dcc_infra::git::run_git_output;
use dcc_infra::skills_context::{
    read_managed_names, AGENTS_BLOCK_END, AGENTS_BLOCK_START, MANAGED_MARKER_FILE,
};

/// Where each provider's copies of the skills go.
const SKILL_ROOTS: [&str; 3] = [".claude/skills", ".agents/skills", ".grok/skills"];
const CURSOR_RULES: &str = ".cursor/rules";
const INSTRUCTION_FILES: [&str; 3] = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
const HEADER: &str = "# Dev Command Center: what it writes for the agents";

/// Hides from git what DCC wrote into `checkout`. A failure leaves the
/// exclude file as it was; the turn goes on.
pub(crate) fn hide_generated(checkout: &str) -> Result<(), String> {
    let written = written_paths(Path::new(checkout));
    if written.is_empty() {
        return Ok(());
    }
    let shown = untracked(checkout, &written)?;
    let hidden: Vec<&String> = written
        .iter()
        .filter(|path| shown.iter().any(|file| covers(path, file)))
        .collect();
    if hidden.is_empty() {
        return Ok(());
    }
    let (exclude, prefix) = exclude_file(checkout)?;
    let current = fs::read_to_string(&exclude).unwrap_or_default();
    let mut next = current.clone();
    for path in hidden {
        let line = format!("/{prefix}{path}");
        if current.lines().any(|existing| existing.trim() == line) {
            continue;
        }
        if !next.contains(HEADER) {
            if !next.is_empty() && !next.ends_with('\n') {
                next.push('\n');
            }
            next.push_str(HEADER);
            next.push('\n');
        }
        if !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&line);
        next.push('\n');
    }
    if next == current {
        return Ok(());
    }
    if let Some(dir) = exclude.parent() {
        fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    fs::write(&exclude, next).map_err(|error| format!("{}: {error}", exclude.display()))
}

/// The paths DCC wrote, relative to the checkout; a folder ends in `/`.
fn written_paths(checkout: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    for root in SKILL_ROOTS {
        let names = read_managed_names(&checkout.join(root));
        if names.is_empty() {
            continue;
        }
        paths.extend(names.iter().map(|name| format!("{root}/{name}/")));
        paths.push(format!("{root}/{MANAGED_MARKER_FILE}"));
    }
    let cursor = read_managed_names(&checkout.join(CURSOR_RULES));
    if !cursor.is_empty() {
        paths.extend(cursor.iter().map(|name| format!("{CURSOR_RULES}/{name}.mdc")));
        paths.push(format!("{CURSOR_RULES}/{MANAGED_MARKER_FILE}"));
    }
    // The agent's draft of the tests, until the person reviews it.
    if checkout.join(TESTING_DRAFT_FILE).is_file() {
        paths.push(TESTING_DRAFT_FILE.to_string());
    }
    for file in INSTRUCTION_FILES {
        if let Ok(text) = fs::read_to_string(checkout.join(file)) {
            if only_dcc_blocks(&text) {
                paths.push(file.to_string());
            }
        }
    }
    paths
}

/// True when `text` holds a DCC block and nothing of the person's.
fn only_dcc_blocks(text: &str) -> bool {
    let mut rest = text.to_string();
    let mut found = false;
    for (start, end) in [
        (RULES_BLOCK_START, RULES_BLOCK_END),
        (AGENTS_BLOCK_START, AGENTS_BLOCK_END),
    ] {
        if let (Some(from), Some(to)) = (rest.find(start), rest.find(end)) {
            if from < to {
                rest.replace_range(from..to + end.len(), "");
                found = true;
            }
        }
    }
    found && rest.trim().is_empty()
}

/// The files under `paths` git would show as new (not tracked, not ignored).
fn untracked(checkout: &str, paths: &[String]) -> Result<Vec<String>, String> {
    let mut args = vec!["ls-files", "--others", "--exclude-standard", "-z", "--"];
    args.extend(paths.iter().map(String::as_str));
    let output = run_git_output(checkout, &args)?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter(|file| !file.is_empty())
        .map(str::to_string)
        .collect())
}

/// Whether `file` is `path` or lies in it.
fn covers(path: &str, file: &str) -> bool {
    match path.strip_suffix('/') {
        Some(_) => file.starts_with(path),
        None => file == path,
    }
}

/// The repository's `info/exclude` (shared by its worktrees) and where the
/// checkout sits in its worktree, for the patterns.
fn exclude_file(checkout: &str) -> Result<(PathBuf, String), String> {
    let output = run_git_output(checkout, &["rev-parse", "--git-common-dir", "--show-prefix"])?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines();
    let common = lines.next().unwrap_or_default().trim();
    let prefix = lines.next().unwrap_or_default().trim().to_string();
    if common.is_empty() {
        return Err("git gave no common dir".into());
    }
    let common = Path::new(checkout).join(common);
    Ok((common.join("info").join("exclude"), prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).to_string()
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        git(dir.path(), &["config", "user.email", "t@t"]);
        git(dir.path(), &["config", "user.name", "t"]);
        fs::write(dir.path().join("README.md"), "x\n").unwrap();
        git(dir.path(), &["add", "README.md"]);
        git(dir.path(), &["commit", "-q", "-m", "init"]);
        dir
    }

    fn skill(root: &Path, name: &str) {
        let record: dcc_infra::skills::SkillRecord = serde_json::from_value(serde_json::json!({
            "name": name,
            "description": format!("Faz {name}."),
            "body": format!("Corpo de {name}."),
            "targetAgents": ["claude", "codex", "grok", "cursor"],
        }))
        .unwrap();
        dcc_infra::skills::save_skill(root.to_str().unwrap(), record).unwrap();
    }

    fn status(dir: &Path) -> Vec<String> {
        git(dir, &["status", "--porcelain", "--untracked-files=all"])
            .lines()
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn what_dcc_wrote_in_a_worktree_leaves_its_changes() {
        let project = repo();
        skill(project.path(), "design");
        git(project.path(), &["add", ".devcommandcenter"]);
        git(project.path(), &["commit", "-q", "-m", "skills"]);
        let worktree = project.path().join("wt");
        git(project.path(), &["worktree", "add", "-q", worktree.to_str().unwrap()]);
        let checkout = worktree.to_str().unwrap();
        crate::turn_skills::ensure_skills_in(checkout, checkout).unwrap();
        fs::write(
            worktree.join("CLAUDE.md"),
            format!("{RULES_BLOCK_START}\nregra\n{RULES_BLOCK_END}\n"),
        )
        .unwrap();
        assert!(!status(&worktree).is_empty());
        hide_generated(checkout).unwrap();
        assert_eq!(status(&worktree), Vec::<String>::new());
        // A second turn adds nothing.
        let exclude = project.path().join(".git/info/exclude");
        let once = fs::read_to_string(&exclude).unwrap();
        assert!(once.contains("/.grok/skills/design/"));
        hide_generated(checkout).unwrap();
        assert_eq!(fs::read_to_string(&exclude).unwrap(), once);
    }

    #[test]
    fn the_persons_own_text_and_a_tracked_file_still_show() {
        let project = repo();
        let root = project.path();
        skill(root, "design");
        let checkout = root.to_str().unwrap();
        crate::turn_skills::ensure_skills_in(checkout, checkout).unwrap();
        // The marker is committed, as in a repository that kept it.
        git(root, &["add", "-f", ".agents/skills/.dcc-managed.json"]);
        git(root, &["commit", "-q", "-m", "marker"]);
        fs::write(root.join(".agents/skills/.dcc-managed.json"), "[\"design\",\"x\"]").unwrap();
        fs::write(
            root.join("CLAUDE.md"),
            format!("Minha nota.\n\n{RULES_BLOCK_START}\nregra\n{RULES_BLOCK_END}\n"),
        )
        .unwrap();
        hide_generated(checkout).unwrap();
        let shown = status(root);
        assert!(shown.iter().any(|line| line.ends_with("CLAUDE.md")), "{shown:?}");
        assert!(shown.iter().any(|line| line.ends_with(".agents/skills/.dcc-managed.json")));
        // The skills' source is the person's too.
        assert!(shown.iter().any(|line| line.contains(".devcommandcenter/")));
        assert!(!shown.iter().any(|line| line.contains(".grok/")), "{shown:?}");
    }

    #[test]
    fn a_project_without_dcc_files_is_left_alone() {
        let project = repo();
        fs::create_dir_all(project.path().join(".claude/skills/mine")).unwrap();
        fs::write(project.path().join(".claude/skills/mine/SKILL.md"), "x").unwrap();
        hide_generated(project.path().to_str().unwrap()).unwrap();
        assert!(!project.path().join(".git/info/exclude").exists()
            || !fs::read_to_string(project.path().join(".git/info/exclude"))
                .unwrap()
                .contains(HEADER));
    }
}
