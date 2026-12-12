//! Whether a task's branch has commits of its own. A task starts from the
//! person's local base branch, which may be ahead of the remote one; against
//! the remote, the person's own unpushed commits look like the task's and a
//! task that changed nothing reads as ready for a pull request.

use crate::git_command::run_git_output;
use crate::workspace_git::resolve_current_branch_name;

/// Whether everything committed in `root` is already in the local `base`.
/// False on the base branch itself: its unpushed commits are its own.
pub fn none_since(root: &str, base: &str) -> bool {
    if resolve_current_branch_name(root).is_ok_and(|branch| branch == base) {
        return false;
    }
    let base = format!("refs/heads/{base}");
    run_git_output(root, &["merge-base", "--is-ancestor", "HEAD", &base])
        .is_ok_and(|output| output.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(root: &std::path::Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}");
    }

    #[test]
    fn a_task_owns_only_what_it_committed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q", "-b", "main"]);
        git(root, &["commit", "-q", "--allow-empty", "-m", "unpushed"]);
        let path = root.to_str().unwrap();
        assert!(!none_since(path, "main"), "the base's own commits");
        git(root, &["checkout", "-q", "--detach"]);
        assert!(none_since(path, "main"), "a task that changed nothing");
        git(root, &["commit", "-q", "--allow-empty", "-m", "task"]);
        assert!(!none_since(path, "main"), "a task with a commit");
        assert!(!none_since(path, "gone"));
    }
}
