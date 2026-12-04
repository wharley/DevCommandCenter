//! The changes a review of the DCC plugin reads (`dcc_review_changes`): what
//! is not committed in a checkout, new files included, or everything since a
//! base (`main`: the branch's work, committed or not).

use std::path::Path;
use std::process::{Command, Output};

/// Git's empty tree: what a repository with no commit yet is compared with.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// A new file larger than this is named, not shown.
const MAX_NEW_FILE_BYTES: u64 = 64 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    /// What was compared, in a few words.
    pub scope: String,
    pub files: Vec<String>,
    pub patch: String,
    /// The patch was cut at the size asked for.
    pub truncated: bool,
}

pub fn collect(checkout: &Path, base: Option<&str>, max_chars: usize) -> Result<ChangeSet, String> {
    let (from, scope) = match base.map(str::trim).filter(|base| !base.is_empty()) {
        Some(base) => {
            if base.starts_with('-') || base.chars().any(char::is_whitespace) || base.len() > 200 {
                return Err(format!("`{base}` is not a Git reference"));
            }
            let commit = rev_parse(checkout, &format!("{base}^{{commit}}"))
                .ok_or_else(|| format!("`{base}` is not a commit in this repository"))?;
            let merge_base = text(git(checkout, &["merge-base", &commit, "HEAD"])?)
                .ok_or_else(|| format!("`{base}` and HEAD share no history"))?;
            let short: String = merge_base.chars().take(8).collect();
            let scope = format!("the changes since `{base}` (from {short}), committed or not");
            (merge_base, scope)
        }
        None => (
            rev_parse(checkout, "HEAD^{commit}").unwrap_or_else(|| EMPTY_TREE.to_string()),
            "the changes not committed yet".to_string(),
        ),
    };
    let mut files = lines(git(checkout, &["diff", "--name-only", &from])?);
    let untracked = lines(git(
        checkout,
        &["ls-files", "--others", "--exclude-standard"],
    )?);
    let tracked = git(checkout, &["diff", "--no-color", "--no-ext-diff", &from])?;
    let mut patch = String::from_utf8_lossy(&tracked.stdout).to_string();
    for file in &untracked {
        patch.push_str(&new_file_patch(checkout, file));
        files.push(file.clone());
    }
    let truncated = patch.chars().count() > max_chars;
    if truncated {
        patch = patch.chars().take(max_chars).collect();
    }
    Ok(ChangeSet {
        scope,
        files,
        patch,
        truncated,
    })
}

/// A new file the way `git diff` would show it, or a line naming it when it
/// is large or not text.
fn new_file_patch(checkout: &Path, file: &str) -> String {
    let path = checkout.join(file);
    let header = format!("diff --git a/{file} b/{file}\nnew file (not added to Git yet)\n");
    let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    if size > MAX_NEW_FILE_BYTES {
        return format!("{header}(large file, {size} bytes: read it from the checkout)\n");
    }
    match std::fs::read(&path).map(String::from_utf8) {
        Ok(Ok(content)) => {
            let body: String = content.lines().map(|line| format!("+{line}\n")).collect();
            format!("{header}--- /dev/null\n+++ b/{file}\n{body}")
        }
        _ => format!("{header}(not text)\n"),
    }
}

fn git(checkout: &Path, args: &[&str]) -> Result<Output, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(checkout)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "git {}: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn rev_parse(checkout: &Path, what: &str) -> Option<String> {
    text(git(checkout, &["rev-parse", "--verify", "--quiet", what]).ok()?)
}

fn text(output: Output) -> Option<String> {
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!value.is_empty()).then_some(value)
}

fn lines(output: Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn run(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    fn repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("cart.ts"), "export const total = 1;\n").unwrap();
        run(&root, &["add", "."]);
        run(&root, &["commit", "-q", "-m", "init"]);
        (dir, root)
    }

    #[test]
    fn uncommitted_changes_and_new_files_are_read() {
        let (_dir, root) = repo();
        std::fs::write(root.join("cart.ts"), "export const total = 2;\n").unwrap();
        std::fs::write(root.join("tax.ts"), "export const tax = 0.1;\n").unwrap();
        let changes = collect(&root, None, 10_000).unwrap();
        assert_eq!(changes.scope, "the changes not committed yet");
        assert_eq!(
            changes.files,
            vec!["cart.ts".to_string(), "tax.ts".to_string()]
        );
        assert!(
            changes.patch.contains("+export const total = 2;"),
            "{}",
            changes.patch
        );
        assert!(
            changes
                .patch
                .contains("+++ b/tax.ts\n+export const tax = 0.1;"),
            "{}",
            changes.patch
        );
        assert!(!changes.truncated);
    }

    #[test]
    fn a_base_brings_the_branchs_commits_too() {
        let (_dir, root) = repo();
        run(&root, &["checkout", "-q", "-b", "feature"]);
        std::fs::write(root.join("cart.ts"), "export const total = 3;\n").unwrap();
        run(&root, &["commit", "-q", "-am", "work"]);
        assert!(collect(&root, None, 10_000).unwrap().files.is_empty());
        let changes = collect(&root, Some("main"), 10_000).unwrap();
        assert!(
            changes.scope.starts_with("the changes since `main`"),
            "{}",
            changes.scope
        );
        assert_eq!(changes.files, vec!["cart.ts".to_string()]);
        assert!(collect(&root, Some("--output=/tmp/x"), 10).is_err());
        assert!(collect(&root, Some("nope"), 10).is_err());
    }

    #[test]
    fn a_large_patch_is_cut_and_says_so() {
        let (_dir, root) = repo();
        std::fs::write(root.join("cart.ts"), "x\n".repeat(500)).unwrap();
        let changes = collect(&root, None, 100).unwrap();
        assert!(changes.truncated);
        assert_eq!(changes.patch.chars().count(), 100);
    }

    #[test]
    fn a_repository_with_no_commit_compares_with_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        run(&root, &["init", "-q"]);
        std::fs::write(root.join("a.txt"), "hello\n").unwrap();
        let changes = collect(&root, None, 1_000).unwrap();
        assert_eq!(changes.files, vec!["a.txt".to_string()]);
    }
}
