//! One commit for the stage: its message, refs and files against the first
//! parent, and both sides of a file for the diff.

use dcc_core::domain::git_history::{CommitDetail, CommitFile, CommitFileStatus, CommitFileTexts};

use super::refs::parse_record;
use super::{git_stdout, is_object_name};

/// A side bigger than this is not diffed.
const TEXT_MAX: usize = 2 * 1024 * 1024;

pub fn read_commit(root: &str, sha: &str) -> Result<CommitDetail, String> {
    if !is_object_name(sha) {
        return Err(format!("not a commit: {sha}"));
    }
    let out = git_stdout(
        root,
        &[
            "show",
            "-s",
            "--no-color",
            "--decorate=full",
            "--format=%H%x00%P%x00%an%x00%ae%x00%at%x00%D%x00%s%x1f%b",
            sha,
        ],
    )?;
    let text = String::from_utf8_lossy(&out);
    let (head, body) = text.split_once('\u{1f}').unwrap_or((&text, ""));
    let commit = parse_record(head).ok_or_else(|| format!("not a commit: {sha}"))?;
    let parent = commit.parents.first().cloned();
    let files = files(root, &commit.sha, parent.as_deref())?;
    Ok(CommitDetail {
        commit,
        body: body.trim().to_string(),
        files,
    })
}

/// `git diff-tree` against the first parent, or the whole tree of a root.
fn files(root: &str, sha: &str, parent: Option<&str>) -> Result<Vec<CommitFile>, String> {
    let diff = |kind: &str| -> Result<Vec<u8>, String> {
        let mut args = vec!["diff-tree", "-r", "-M", "-z", "--no-commit-id", kind];
        match parent {
            Some(parent) => args.extend([parent, sha]),
            None => args.extend(["--root", sha]),
        }
        git_stdout(root, &args)
    };
    let mut files = parse_name_status(&diff("--name-status")?);
    let stats = parse_numstat(&diff("--numstat")?);
    for file in &mut files {
        if let Some((_, added, deleted)) = stats.iter().find(|(path, _, _)| *path == file.path) {
            file.additions = *added;
            file.deletions = *deleted;
        }
    }
    Ok(files)
}

/// `-z --name-status`: `M\0path\0`, `R100\0old\0new\0`.
pub(super) fn parse_name_status(out: &[u8]) -> Vec<CommitFile> {
    let text = String::from_utf8_lossy(out);
    let mut tokens = text.split('\0').filter(|token| !token.is_empty());
    let mut files = Vec::new();
    while let Some(code) = tokens.next() {
        let status = match code.chars().next() {
            Some('A') => CommitFileStatus::Added,
            Some('D') => CommitFileStatus::Deleted,
            Some('R') => CommitFileStatus::Renamed,
            Some('C') => CommitFileStatus::Copied,
            Some('T') => CommitFileStatus::TypeChanged,
            _ => CommitFileStatus::Modified,
        };
        let moved = matches!(status, CommitFileStatus::Renamed | CommitFileStatus::Copied);
        let first = tokens.next().unwrap_or_default().to_string();
        let (path, old_path) = if moved {
            (tokens.next().unwrap_or_default().to_string(), Some(first))
        } else {
            (first, None)
        };
        files.push(CommitFile {
            path,
            old_path,
            status,
            additions: None,
            deletions: None,
        });
    }
    files
}

/// `-z --numstat`: `a\td\tpath\0`, or `a\td\t\0old\0new\0` for a rename;
/// `-\t-` for a binary file.
pub(super) fn parse_numstat(out: &[u8]) -> Vec<(String, Option<u32>, Option<u32>)> {
    let text = String::from_utf8_lossy(out);
    let mut tokens = text.split('\0');
    let mut stats = Vec::new();
    while let Some(entry) = tokens.next() {
        if entry.is_empty() {
            continue;
        }
        let mut parts = entry.splitn(3, '\t');
        let added = parts.next().and_then(|n| n.parse().ok());
        let deleted = parts.next().and_then(|n| n.parse().ok());
        let path = match parts.next() {
            Some("") | None => {
                let _old = tokens.next();
                tokens.next().unwrap_or_default().to_string()
            }
            Some(path) => path.to_string(),
        };
        stats.push((path, added, deleted));
    }
    stats
}

/// Both sides of `path` in `sha` (the first parent's under `old_path`).
pub fn read_commit_file(
    root: &str,
    sha: &str,
    path: &str,
    old_path: Option<&str>,
) -> Result<CommitFileTexts, String> {
    if !is_object_name(sha) {
        return Err(format!("not a commit: {sha}"));
    }
    let parent = git_stdout(
        root,
        &["rev-parse", "--verify", "--quiet", &format!("{sha}^1")],
    )
    .ok()
    .map(|out| String::from_utf8_lossy(&out).trim().to_string())
    .filter(|parent| !parent.is_empty());
    let blob = |revision: &str, path: &str| -> Option<Vec<u8>> {
        git_stdout(root, &["cat-file", "blob", &format!("{revision}:{path}")]).ok()
    };
    let original = parent
        .as_deref()
        .and_then(|parent| blob(parent, old_path.unwrap_or(path)))
        .unwrap_or_default();
    let modified = blob(sha, path).unwrap_or_default();
    let binary =
        |bytes: &[u8]| bytes.len() > TEXT_MAX || bytes.iter().take(8000).any(|byte| *byte == 0);
    if binary(&original) || binary(&modified) {
        return Ok(CommitFileTexts {
            binary: true,
            ..Default::default()
        });
    }
    Ok(CommitFileTexts {
        original: String::from_utf8_lossy(&original).into_owned(),
        modified: String::from_utf8_lossy(&modified).into_owned(),
        binary: false,
    })
}
