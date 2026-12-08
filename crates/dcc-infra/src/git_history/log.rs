//! A page of the history: the task's line (`HEAD`, its upstream, the base)
//! or every branch, in topological order so the graph's lanes hold; one
//! file's history (`--follow`); or a search over message, author and hash.

use std::collections::HashSet;

use dcc_core::domain::git_history::{LogCommit, LogPage, LogQuery, LogScope};

use super::refs::{parse_records, RECORD};
use super::{git_stdout, is_object_name, resolve};

/// Commits per page.
pub const LOG_PAGE: usize = 100;
/// The most one call reads.
const LOG_MAX: usize = 500;

pub fn read_log(root: &str, query: &LogQuery) -> Result<LogPage, String> {
    let limit = match query.limit {
        0 => LOG_PAGE,
        n => n.min(LOG_MAX),
    };
    let head = resolve(root, "HEAD");
    let Some(head_sha) = head.clone() else {
        // No commit yet: an empty history, not an error.
        return Ok(LogPage::default());
    };
    let revisions = revisions(root, query, &head_sha);
    let search = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|search| !search.is_empty());
    if let Some(search) = search {
        let commits = search_log(root, &revisions, query.path.as_deref(), search, limit)?;
        return Ok(LogPage {
            commits,
            has_more: false,
            head,
        });
    }
    let skip = format!("--skip={}", query.skip);
    let count = format!("-n{}", limit + 1);
    let mut args = vec![
        "log",
        "--topo-order",
        "--no-color",
        "--decorate=full",
        RECORD,
        &skip,
        &count,
    ];
    if query.path.is_some() {
        args.push("--follow");
    }
    args.extend(revisions.iter().map(String::as_str));
    if let Some(path) = query.path.as_deref() {
        args.extend(["--", path]);
    }
    let mut commits = parse_records(&git_stdout(root, &args)?);
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    Ok(LogPage {
        commits,
        has_more,
        head,
    })
}

/// What the log walks from.
fn revisions(root: &str, query: &LogQuery, head: &str) -> Vec<String> {
    // One file's history follows the task's own line.
    if query.path.is_some() {
        return vec![head.to_string()];
    }
    match query.scope {
        LogScope::All => ["--branches", "--remotes", "--tags", "HEAD"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        LogScope::Task => {
            let mut revisions = vec![head.to_string()];
            let upstream = resolve(root, "@{upstream}");
            let base = query
                .base
                .as_deref()
                .filter(|base| !base.starts_with('-'))
                .and_then(|base| {
                    resolve(root, base).or_else(|| resolve(root, &format!("origin/{base}")))
                });
            for sha in [upstream, base].into_iter().flatten() {
                if !revisions.contains(&sha) {
                    revisions.push(sha);
                }
            }
            revisions
        }
    }
}

/// Message or author matches, and a hash, newest first.
fn search_log(
    root: &str,
    revisions: &[String],
    path: Option<&str>,
    search: &str,
    limit: usize,
) -> Result<Vec<LogCommit>, String> {
    let count = format!("-n{limit}");
    let run = |filter: &str| -> Result<Vec<LogCommit>, String> {
        let mut args = vec![
            "log",
            "--no-color",
            "--decorate=full",
            RECORD,
            &count,
            "--regexp-ignore-case",
            "--fixed-strings",
            filter,
        ];
        args.extend(revisions.iter().map(String::as_str));
        if let Some(path) = path {
            args.extend(["--", path]);
        }
        Ok(parse_records(&git_stdout(root, &args)?))
    };
    let mut found = run(&format!("--grep={search}"))?;
    found.extend(run(&format!("--author={search}"))?);
    if is_object_name(search) {
        if let Some(sha) = resolve(root, search) {
            let one = git_stdout(
                root,
                &["log", "-1", "--no-color", "--decorate=full", RECORD, &sha],
            )?;
            found.extend(parse_records(&one));
        }
    }
    let mut seen = HashSet::new();
    found.retain(|commit| seen.insert(commit.sha.clone()));
    found.sort_by(|left, right| right.at.cmp(&left.at));
    found.truncate(limit);
    Ok(found)
}
