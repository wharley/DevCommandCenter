//! What the "Histórico" tab needs besides the log: where HEAD is (a commit
//! made since the last read reloads the list), and which branch each of
//! the project's worktrees has out, so a branch that is another task's
//! shows that task.

use super::{git_stdout, resolve};

/// The commit HEAD names; none before the first commit.
pub fn read_head(root: &str) -> Option<String> {
    resolve(root, "HEAD")
}

/// Commits HEAD has past `base` (or `origin/<base>` when only that exists).
pub fn commits_ahead(root: &str, base: &str) -> Option<usize> {
    if base.starts_with('-') {
        return None;
    }
    let base = resolve(root, base).or_else(|| resolve(root, &format!("origin/{base}")))?;
    let range = format!("{base}..HEAD");
    let out = git_stdout(root, &["rev-list", "--count", &range]).ok()?;
    String::from_utf8_lossy(&out).trim().parse().ok()
}

/// Each worktree's branch and folder, as `git worktree list` gives them.
/// A detached worktree has no branch and is left out.
pub fn worktree_branches(root: &str) -> Vec<(String, String)> {
    git_stdout(root, &["worktree", "list", "--porcelain"])
        .map(|out| parse_worktrees(&String::from_utf8_lossy(&out)))
        .unwrap_or_default()
}

fn parse_worktrees(listing: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut folder: Option<&str> = None;
    for line in listing.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            folder = Some(path);
        } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
            if let Some(path) = folder.take() {
                found.push((branch.to_string(), path.to_string()));
            }
        } else if line.is_empty() {
            folder = None;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::parse_worktrees;

    #[test]
    fn reads_each_worktrees_branch() {
        let listing = "worktree /repo\nHEAD abc\nbranch refs/heads/main\n\n\
                       worktree /wt/a\nHEAD def\nbranch refs/heads/feat/x\n\n\
                       worktree /wt/b\nHEAD 123\ndetached\n";
        assert_eq!(
            parse_worktrees(listing),
            vec![
                ("main".to_string(), "/repo".to_string()),
                ("feat/x".to_string(), "/wt/a".to_string()),
            ]
        );
    }
}
