//! Where a new worktree's dependencies can come from. The project's checkout
//! first; when it cannot serve (on another branch with another lockfile, not
//! installed, on another disk), the project's other worktrees, so a checkout
//! left on a work branch does not cost every task from `main` its install.
//! The same rule holds for every source: the lockfiles match byte for byte.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{plan, Planned};

/// More worktrees than this are not worth planning against.
const MAX_CANDIDATES: usize = 24;

/// The checkout's plan, else the first other worktree that has the same
/// lockfiles installed. With none, what the checkout said.
pub fn plan_any(source: &Path, worktree: &Path) -> Planned {
    let first = plan(source, worktree);
    if matches!(first, Planned::Clone(_)) {
        return first;
    }
    others(source, worktree)
        .into_iter()
        .map(|other| plan(&other, worktree))
        .find(|planned| matches!(planned, Planned::Clone(_)))
        .unwrap_or(first)
}

/// The project's other worktrees, as git lists them: not the checkout, not
/// the new worktree, only folders still there.
fn others(source: &Path, worktree: &Path) -> Vec<PathBuf> {
    let Ok(output) = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(source)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let skip = [same(source), same(worktree)];
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .filter(|path| path.is_dir() && !skip.contains(&same(path)))
        .take(MAX_CANDIDATES)
        .collect()
}

fn same(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}
