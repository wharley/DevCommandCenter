//! A folder of DCC's own (an agent's home, a conversation without a
//! project) as an empty repository with one empty commit: its task starts
//! on `main` like any other, undo works there, and it never answers for a
//! repository the folder happens to be inside of.

use std::path::Path;

use crate::git_command::{git_output_err, run_git_output};

fn git(root: &Path, args: &[&str]) -> Result<(), String> {
    let output = run_git_output(&root.to_string_lossy(), args)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(git_output_err(
            &format!("git {}", args.first().copied().unwrap_or_default()),
            &output.stderr,
        ))
    }
}

/// Makes `root`'s repository, or finishes one left half made.
pub fn ensure(root: &Path, commit_message: &str) -> Result<(), String> {
    if !root.join(".git").exists() {
        git(root, &["init", "-q", "-b", "main"])?;
    }
    let has_commit = run_git_output(
        &root.to_string_lossy(),
        &["rev-parse", "-q", "--verify", "HEAD"],
    )
    .is_ok_and(|output| output.status.success());
    if has_commit {
        return Ok(());
    }
    git(
        root,
        &[
            "-c",
            "user.name=DCC",
            "-c",
            "user.email=dcc@localhost",
            // The person's signing key and hooks have no part in it.
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--no-verify",
            "--allow-empty",
            "-m",
            commit_message,
        ],
    )
}
