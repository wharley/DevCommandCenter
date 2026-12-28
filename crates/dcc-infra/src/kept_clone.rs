//! Cloning into a folder that already is that repository: a project removed
//! from DCC leaves its folder, so bringing it back opens what is there
//! instead of failing the clone. Nothing in the folder changes; only the
//! base is brought up to date, and without network the last copy answers.

use std::path::Path;

use dcc_core::domain::repository::remote_key;

use crate::git::{is_git_repo, run_git_output_with_timeout, GIT_LOCAL_TIMEOUT};
use crate::git_access::GitAccess;
use crate::git_transfer::run_git_transfer;

/// Whether `destination` already holds a clone of `url` with `branch`.
pub fn reuse(destination: &Path, url: &str, branch: &str, access: &GitAccess) -> bool {
    if !destination.join(".git").exists() || !is_git_repo(destination) {
        return false;
    }
    let read = |args: &[&str]| {
        run_git_output_with_timeout(&destination.to_string_lossy(), args, GIT_LOCAL_TIMEOUT)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    let Some(origin) = read(&["remote", "get-url", "origin"]) else {
        return false;
    };
    let same = match (remote_key(&origin), remote_key(url)) {
        (Some(there), Some(asked)) => there == asked,
        _ => origin == url.trim(),
    };
    if !same {
        return false;
    }
    let tracking = format!("refs/remotes/origin/{branch}");
    let _ = run_git_transfer(
        vec![
            "fetch".into(),
            "origin".into(),
            format!("+refs/heads/{branch}:{tracking}").into(),
        ],
        Some(destination),
        access,
        "git fetch failed",
    );
    // A clone stopped before any commit arrived has no base to start from.
    read(&["rev-parse", "--verify", "--quiet", &tracking]).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn only_the_same_repository_is_opened_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "trunk"]);
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let url = format!("file://{}", origin.display());
        git(dir.path(), &["clone", "-q", &url, "copy"]);
        let copy = dir.path().join("copy");
        std::fs::write(copy.join("nota.txt"), "minha").unwrap();
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "two"]);

        assert!(reuse(&copy, &url, "trunk", &GitAccess::default()));
        assert_eq!(
            std::fs::read_to_string(copy.join("nota.txt")).unwrap(),
            "minha"
        );
        let base = Command::new("git")
            .args(["log", "-1", "--format=%s", "origin/trunk"])
            .current_dir(&copy)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&base.stdout).trim(), "two");

        assert!(!reuse(
            &copy,
            "https://github.com/acme/app",
            "trunk",
            &GitAccess::default()
        ));
        assert!(!reuse(&copy, &url, "gone", &GitAccess::default()));
        assert!(!reuse(
            &dir.path().join("none"),
            &url,
            "trunk",
            &GitAccess::default()
        ));
        // A clone that was stopped.
        let empty = dir.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        git(&empty, &["init", "-q"]);
        assert!(!reuse(&empty, &url, "trunk", &GitAccess::default()));
    }
}
