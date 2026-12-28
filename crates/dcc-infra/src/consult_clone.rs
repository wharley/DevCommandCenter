//! The Git side of "Só consultar" (`dcc_core::domain::consult`): only the
//! latest commit is cloned, a folder already cloned is brought up to date
//! instead of failing the clone, and a clone that never finished is made
//! again.

use std::path::Path;

use dcc_core::{CoreError, Result};

use crate::git::{is_git_repo, run_git_output_with_timeout, GIT_LOCAL_TIMEOUT};
use crate::git_access::GitAccess;
use crate::git_transfer::run_git_transfer;

/// `--depth 1` goes right after `clone`.
pub fn shallow_clone_args(mut args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    args.splice(1..1, ["--depth".into(), "1".into()]);
    args
}

/// The branch of a consultation cloned before, moved to its latest commit;
/// `None` when the folder is not a clone yet, or holds a clone that was
/// stopped before any commit arrived (it is removed so the clone starts
/// over). A shallow copy cannot
/// fast-forward, so it fetches the tip and resets to it, but only while
/// nothing in the folder was changed. A failed fetch (no network) or a
/// changed folder keeps what is there: an older copy still answers.
pub fn refresh_existing(destination: &Path) -> Result<Option<String>> {
    if !destination.join(".git").exists() || !is_git_repo(destination) {
        return Ok(None);
    }
    let dir = destination.to_string_lossy().to_string();
    if never_finished(&dir) {
        std::fs::remove_dir_all(destination).map_err(|error| {
            CoreError::Git(format!(
                "could not remove the unfinished clone at {}: {error}",
                destination.display()
            ))
        })?;
        return Ok(None);
    }
    let head = run_git_output_with_timeout(
        &dir,
        ["rev-parse", "--abbrev-ref", "HEAD"],
        GIT_LOCAL_TIMEOUT,
    )
    .map_err(CoreError::Git)?;
    let branch = String::from_utf8_lossy(&head.stdout).trim().to_string();
    if !head.status.success() || branch.is_empty() || branch == "HEAD" {
        return Err(CoreError::Git(format!(
            "could not read the branch of {}",
            destination.display()
        )));
    }
    let clean = run_git_output_with_timeout(&dir, ["status", "--porcelain"], GIT_LOCAL_TIMEOUT)
        .is_ok_and(|status| status.status.success() && status.stdout.is_empty());
    let fetched = clean
        && run_git_transfer(
            ["fetch", "--depth", "1", "origin", branch.as_str()]
                .map(Into::into)
                .to_vec(),
            Some(destination),
            &GitAccess::default(),
            "git fetch failed",
        )
        .is_ok();
    if fetched {
        let _ =
            run_git_output_with_timeout(&dir, ["reset", "--hard", "FETCH_HEAD"], GIT_LOCAL_TIMEOUT);
    }
    Ok(Some(branch))
}

/// No commit and no ref at all: what a stopped `git clone` leaves (its
/// `HEAD` still points at the placeholder branch), with nothing of anyone's
/// in it.
fn never_finished(dir: &str) -> bool {
    let has_head = run_git_output_with_timeout(
        dir,
        ["rev-parse", "--verify", "--quiet", "HEAD"],
        GIT_LOCAL_TIMEOUT,
    )
    .is_ok_and(|output| output.status.success());
    if has_head {
        return false;
    }
    run_git_output_with_timeout(dir, ["for-each-ref", "--count=1"], GIT_LOCAL_TIMEOUT)
        .is_ok_and(|output| output.status.success() && output.stdout.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn depth_goes_right_after_clone() {
        let args = shallow_clone_args(vec!["clone".into(), "--branch".into(), "main".into()]);
        assert_eq!(args, ["clone", "--depth", "1", "--branch", "main"]);
    }

    #[test]
    fn a_folder_cloned_before_is_pulled_and_kept() {
        let dir = tempfile::tempdir().expect("temp dir");
        let origin = dir.path().join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "trunk"]);
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let copy = dir.path().join("copy");
        let url = format!("file://{}", origin.display());
        git(
            dir.path(),
            &["clone", "-q", "--depth", "1", url.as_str(), "copy"],
        );
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "two"]);

        assert_eq!(refresh_existing(&copy).unwrap().as_deref(), Some("trunk"));
        let log = Command::new("git")
            .args(["log", "-1", "--format=%s"])
            .current_dir(&copy)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "two");
    }

    #[test]
    fn a_changed_folder_is_not_reset() {
        let dir = tempfile::tempdir().expect("temp dir");
        let origin = dir.path().join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "trunk"]);
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let copy = dir.path().join("copy");
        let url = format!("file://{}", origin.display());
        git(
            dir.path(),
            &["clone", "-q", "--depth", "1", url.as_str(), "copy"],
        );
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "two"]);
        std::fs::write(copy.join("nota.txt"), "minha").unwrap();

        assert_eq!(refresh_existing(&copy).unwrap().as_deref(), Some("trunk"));
        assert!(copy.join("nota.txt").exists());
        let log = Command::new("git")
            .args(["log", "-1", "--format=%s"])
            .current_dir(&copy)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "one");
    }

    #[test]
    fn a_clone_stopped_before_any_commit_is_made_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        let copy = dir.path().join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        git(&copy, &["init", "-q", "-b", "trunk"]);

        assert_eq!(refresh_existing(&copy).unwrap(), None);
        assert!(!copy.exists());
    }

    #[test]
    fn a_missing_folder_is_not_a_clone_yet() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(refresh_existing(&dir.path().join("none")).unwrap(), None);
    }
}
