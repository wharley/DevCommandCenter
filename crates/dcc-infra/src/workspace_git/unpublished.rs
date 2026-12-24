//! A branch that was never sent has no remote copy to be compared with:
//! what waits to be sent is every commit no remote branch has.

use crate::git::run_git_output;

/// How many commits of the checkout no remote has: its branch's, or the
/// ones a task's worktree made before it has a branch (`HEAD`, named when
/// it is sent). A branch already sent is compared with its remote copy even
/// when the clone follows only the default branch and git names no upstream
/// for it; one deleted there (its pull request merged) counts none.
pub(super) fn commits(root: &str, branch: Option<&str>, has_remote: bool) -> u32 {
    let Some(branch) = branch.filter(|branch| has_remote && !branch.is_empty()) else {
        return 0;
    };
    let answer = |args: &[&str]| {
        run_git_output(root, args)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let config = |key: &str| answer(&["config", "--get", &format!("branch.{branch}.{key}")]);
    let sent = match config("merge") {
        Some(merge) => {
            let name = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
            let remote = config("remote").unwrap_or_else(|| "origin".to_string());
            format!("refs/remotes/{remote}/{name}")
        }
        None => "--remotes".to_string(),
    };
    answer(&["rev-list", "--count", "HEAD", "--not", &sent])
        .and_then(|count| count.parse().ok())
        .unwrap_or(0)
}

/// Whether the checkout has commits of its own past `head`, where a request
/// was merged. What came from its base since (merged in to bring the branch
/// up to date) is not work. False when `head` is not known here.
pub(super) fn has_commits_after(root: &str, head: Option<&str>, base: Option<&str>) -> bool {
    let Some(head) = head.filter(|head| !head.is_empty()) else {
        return false;
    };
    let base = base.map(|base| format!("--remotes=*/{base}"));
    let mut args = vec!["rev-list", "--count", "--no-merges", "HEAD", "--not", head];
    args.extend(base.as_deref());
    run_git_output(root, &args)
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8_lossy(&output.stdout).trim().parse().ok())
        .is_some_and(|count: u32| count > 0)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::workspace_git::{read_rail_git_status, read_workspace_git_status};

    fn git(root: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    /// Both readings, which must agree.
    fn ahead(root: &Path) -> u32 {
        let root = root.to_str().unwrap();
        let whole = read_workspace_git_status(root).unwrap();
        let rail = read_rail_git_status(root).unwrap();
        assert_eq!(whole.ahead_of_remote_count, rail.ahead_of_remote_count);
        whole.ahead_of_remote_count
    }

    #[test]
    fn a_clone_of_one_branch_still_sees_what_waits_to_be_sent() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, root) = (dir.path().join("remote.git"), dir.path().join("work"));
        git(
            dir.path(),
            &["init", "-q", "--bare", remote.to_str().unwrap()],
        );
        git(
            dir.path(),
            &["init", "-q", "-b", "feat", root.to_str().unwrap()],
        );
        let only_main = "+refs/heads/main:refs/remotes/origin/main";
        for args in [
            &["remote", "add", "origin", remote.to_str().unwrap()][..],
            &["config", "remote.origin.fetch", only_main],
            &["commit", "-q", "--allow-empty", "-m", "sent"],
            &["push", "-q", "-u", "origin", "feat"],
            &["update-ref", "refs/remotes/origin/feat", "HEAD"],
        ] {
            git(&root, args);
        }
        assert_eq!(ahead(&root), 0);
        git(&root, &["commit", "-q", "--allow-empty", "-m", "waiting"]);
        assert_eq!(ahead(&root), 1);
        // Merged and deleted there: nothing to compare with.
        git(&root, &["update-ref", "-d", "refs/remotes/origin/feat"]);
        assert_eq!(ahead(&root), 0);
    }

    #[test]
    fn only_work_after_the_merge_asks_for_another_request() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, root) = (dir.path().join("remote.git"), dir.path().join("work"));
        git(
            dir.path(),
            &["init", "-q", "--bare", remote.to_str().unwrap()],
        );
        git(
            dir.path(),
            &["init", "-q", "-b", "main", root.to_str().unwrap()],
        );
        let commit = |name: &str| {
            std::fs::write(root.join(name), name).unwrap();
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-q", "-m", name]);
        };
        let head = || {
            crate::workspace_git::resolve_current_commit_sha(root.to_str().unwrap())
                .unwrap()
                .unwrap()
        };
        let after =
            |sha: &str| super::has_commits_after(root.to_str().unwrap(), Some(sha), Some("main"));
        commit("base");
        git(
            &root,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(&root, &["push", "-q", "origin", "main"]);
        git(&root, &["checkout", "-q", "-b", "feat"]);
        commit("work");
        let merged = head();
        assert!(!after(&merged));
        // The base moved on and came in: still nothing of its own.
        git(&root, &["checkout", "-q", "main"]);
        commit("elsewhere");
        git(&root, &["push", "-q", "origin", "main"]);
        git(&root, &["checkout", "-q", "feat"]);
        git(&root, &["merge", "-q", "--no-edit", "main"]);
        assert!(!after(&merged));
        commit("more");
        assert!(after(&merged));
        assert!(!after("0123456789012345678901234567890123456789"));
    }

    #[test]
    fn a_branch_never_sent_waits_with_its_own_commits() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, root) = (dir.path().join("remote.git"), dir.path().join("work"));
        git(
            dir.path(),
            &["init", "-q", "--bare", remote.to_str().unwrap()],
        );
        git(
            dir.path(),
            &["init", "-q", "-b", "main", root.to_str().unwrap()],
        );
        let commit = |text: &str| {
            std::fs::write(root.join("a.txt"), text).unwrap();
            git(&root, &["add", "."]);
            git(&root, &["commit", "-qm", text]);
        };
        commit("first");
        assert_eq!(ahead(&root), 0, "nowhere to send it");
        git(
            &root,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(&root, &["push", "-qu", "origin", "main"]);

        // A task's worktree before it has a branch.
        git(&root, &["checkout", "-q", "--detach"]);
        assert_eq!(ahead(&root), 0);
        commit("detached");
        assert_eq!(ahead(&root), 1);
        git(&root, &["checkout", "-qb", "task", "main"]);
        assert_eq!(ahead(&root), 0, "nothing of its own yet");
        commit("one");
        commit("two");
        assert_eq!(ahead(&root), 2);

        // Sent without setting an upstream: a remote has them.
        git(&root, &["push", "-q", "origin", "task"]);
        assert_eq!(ahead(&root), 0);
        // Merged there and deleted: not a branch still to be sent.
        git(&root, &["push", "-qu", "origin", "task"]);
        git(&root, &["push", "-q", "origin", "--delete", "task"]);
        assert_eq!(ahead(&root), 0);
    }
}
