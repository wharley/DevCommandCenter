//! B5: what the "Histórico" tab, a commit on the stage and the editor's
//! blame read from git, and the actions on a commit. Every call is local
//! and short (`GIT_LOCAL_TIMEOUT`); nothing watches in the background.

mod actions;
mod avatars;
mod blame;
mod commit;
mod log;
mod refs;
#[cfg(test)]
mod tests;
mod web;
mod worktrees;

pub use actions::{
    abort_commit_action, create_branch, finish_commit_action, run_commit_action, start_at,
};
pub use avatars::{commit_avatars, noreply_avatar};
pub use blame::read_blame;
pub use commit::{read_commit, read_commit_file};
pub use log::{read_log, LOG_PAGE};
pub use web::commit_web_url;
pub use worktrees::{commits_ahead, read_head, worktree_branches};

use crate::git_command::{git_output_detail, run_git_output};

/// A full or abbreviated object name, never an option or a range.
fn is_object_name(value: &str) -> bool {
    (4..=64).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `git <args>`'s stdout, or git's own message.
fn git_stdout(root: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = run_git_output(root, args)?;
    if !output.status.success() {
        return Err(git_output_detail(&output, "git failed"));
    }
    Ok(output.stdout)
}

/// The commit a revision names, when it names one.
fn resolve(root: &str, revision: &str) -> Option<String> {
    let spec = format!("{revision}^{{commit}}");
    let out = git_stdout(root, &["rev-parse", "--verify", "--quiet", &spec]).ok()?;
    let sha = String::from_utf8_lossy(&out).trim().to_string();
    (!sha.is_empty()).then_some(sha)
}
