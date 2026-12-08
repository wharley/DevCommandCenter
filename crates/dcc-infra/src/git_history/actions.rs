//! Cherry-pick and revert in the task's checkout, and a branch at a commit.
//! An action refuses rather than mix with uncommitted work or an operation
//! under way, and comes back as what happened: a new commit, conflicts to
//! resolve, a refusal, or nothing to apply.

use dcc_core::domain::git_history::{CommitAction, CommitActionOutcome, RefusedReason};

use super::{git_stdout, is_object_name, resolve};
use crate::git_command::run_git_output;
use crate::workspace_git::git_internal_path_exists;

/// What git leaves behind while an operation waits.
const UNDER_WAY: [&str; 5] = [
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "rebase-merge",
    "rebase-apply",
];

fn verb(action: CommitAction) -> &'static str {
    match action {
        CommitAction::CherryPick => "cherry-pick",
        CommitAction::Revert => "revert",
    }
}

pub fn run_commit_action(
    root: &str,
    sha: &str,
    action: CommitAction,
) -> Result<CommitActionOutcome, String> {
    if !is_object_name(sha) {
        return Err(format!("not a commit: {sha}"));
    }
    if UNDER_WAY
        .iter()
        .any(|name| git_internal_path_exists(root, name))
    {
        return Ok(refused(RefusedReason::OperationInProgress));
    }
    let status = git_stdout(root, &["status", "--porcelain", "--untracked-files=no"])?;
    if !status.is_empty() {
        return Ok(refused(RefusedReason::DirtyTree));
    }
    let parents = git_stdout(root, &["rev-list", "--parents", "-n", "1", sha])?;
    if String::from_utf8_lossy(&parents).split_whitespace().count() > 2 {
        return Ok(refused(RefusedReason::MergeCommit));
    }
    let before = resolve(root, "HEAD");
    let output = run_git_output(root, &[verb(action), "--no-edit", sha])?;
    let after = resolve(root, "HEAD");
    if output.status.success() {
        return Ok(match after {
            Some(sha) if after != before => CommitActionOutcome::Landed { sha },
            _ => CommitActionOutcome::Empty,
        });
    }
    let waiting = match action {
        CommitAction::CherryPick => "CHERRY_PICK_HEAD",
        CommitAction::Revert => "REVERT_HEAD",
    };
    if !git_internal_path_exists(root, waiting) {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("git {} failed", verb(action))
        } else {
            message
        });
    }
    let files = unmerged(root)?;
    if files.is_empty() {
        // Stopped with nothing to commit: the change is already here.
        let _ = run_git_output(root, &[verb(action), "--skip"]);
        return Ok(CommitActionOutcome::Empty);
    }
    Ok(CommitActionOutcome::Conflicted { files })
}

fn refused(reason: RefusedReason) -> CommitActionOutcome {
    CommitActionOutcome::Refused { reason }
}

fn unmerged(root: &str) -> Result<Vec<String>, String> {
    let out = git_stdout(root, &["diff", "--name-only", "--diff-filter=U"])?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn has_markers(root: &str, path: &str) -> bool {
    std::fs::read(std::path::Path::new(root).join(path)).is_ok_and(|bytes| {
        String::from_utf8_lossy(&bytes)
            .lines()
            .any(|line| line.starts_with("<<<<<<< ") || line.starts_with(">>>>>>> "))
    })
}

/// "Concluir": the conflicts resolved, the stopped cherry-pick or revert
/// makes its commit. Files still with markers keep it stopped.
pub fn finish_commit_action(
    root: &str,
    action: CommitAction,
) -> Result<CommitActionOutcome, String> {
    let files = unmerged(root)?;
    let open: Vec<String> = files
        .iter()
        .filter(|path| has_markers(root, path))
        .cloned()
        .collect();
    if !open.is_empty() {
        return Ok(CommitActionOutcome::Conflicted { files: open });
    }
    if !files.is_empty() {
        let mut add = vec!["add", "--"];
        add.extend(files.iter().map(String::as_str));
        git_stdout(root, &add)?;
    }
    let before = resolve(root, "HEAD");
    let output = run_git_output(
        root,
        &["-c", "core.editor=true", verb(action), "--continue"],
    )?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if message.is_empty() {
            format!("git {} --continue failed", verb(action))
        } else {
            message
        });
    }
    Ok(match resolve(root, "HEAD") {
        Some(sha) if Some(&sha) != before.as_ref() => CommitActionOutcome::Landed { sha },
        _ => CommitActionOutcome::Empty,
    })
}

/// "Abortar": back to before the cherry-pick or revert.
pub fn abort_commit_action(root: &str, action: CommitAction) -> Result<(), String> {
    git_stdout(root, &[verb(action), "--abort"]).map(|_| ())
}

/// "Criar branch aqui": a branch at the commit, nothing checked out.
pub fn create_branch(root: &str, name: &str, sha: &str) -> Result<(), String> {
    if !is_object_name(sha) {
        return Err(format!("not a commit: {sha}"));
    }
    if name.starts_with('-') {
        return Err(format!("not a branch name: {name}"));
    }
    git_stdout(root, &["check-ref-format", "--branch", name])?;
    git_stdout(root, &["branch", "--no-track", name, sha]).map(|_| ())
}

/// "Nova tarefa daqui": a new task's worktree, still as it was created,
/// moves to the commit (detached, as every task starts). Anything already
/// changed in it is a reason to stop, never to overwrite.
pub fn start_at(root: &str, sha: &str) -> Result<(), String> {
    if !is_object_name(sha) {
        return Err(format!("not a commit: {sha}"));
    }
    let status = git_stdout(root, &["status", "--porcelain", "--untracked-files=no"])?;
    if !status.is_empty() {
        return Err("the new task's checkout already has changes".to_string());
    }
    git_stdout(root, &["switch", "--detach", "--quiet", sha]).map(|_| ())
}
