//! A file's blame for the editor: `git blame --incremental`, against the
//! text on screen (`--contents`) so lines not committed yet come out as
//! such, or at an older revision for "blame antes deste commit".

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use dcc_core::domain::git_history::{Blame, BlameCommit, BlameHunk, BlamePrevious};

use super::{git_stdout, is_object_name};

/// The commit git gives lines that are not committed yet.
const NOT_COMMITTED: &str = "0000000000000000000000000000000000000000";

/// `contents` is the editor's text (none: the file on disk); `revision`
/// blames an older commit instead.
pub fn read_blame(
    root: &str,
    path: &str,
    contents: Option<&str>,
    revision: Option<&str>,
) -> Result<Blame, String> {
    if let Some(revision) = revision {
        if !is_object_name(revision) {
            return Err(format!("not a commit: {revision}"));
        }
    }
    let scratch = match (contents, revision) {
        (Some(text), None) => Some(Scratch::write(text)?),
        _ => None,
    };
    let mut args = vec!["blame", "--incremental", "--root", "--no-textconv"];
    let contents_path = scratch
        .as_ref()
        .map(|scratch| scratch.0.to_string_lossy().to_string());
    if let Some(contents_path) = contents_path.as_deref() {
        args.extend(["--contents", contents_path]);
    }
    if let Some(revision) = revision {
        args.push(revision);
    }
    args.extend(["--", path]);
    let out = git_stdout(root, &args)?;
    Ok(parse_incremental(&String::from_utf8_lossy(&out)))
}

/// The editor's text, in a file `--contents` reads; gone when dropped.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn write(text: &str) -> Result<Self, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let path = std::env::temp_dir().join(format!("dcc-blame-{}-{nanos}", std::process::id()));
        std::fs::write(&path, text).map_err(|error| error.to_string())?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `<sha> <orig> <final> <count>`, then the commit's headers the first time
/// it shows, then `filename <path>`.
pub(super) fn parse_incremental(out: &str) -> Blame {
    let mut hunks = Vec::new();
    let mut commits: HashMap<String, BlameCommit> = HashMap::new();
    let mut order = Vec::new();
    let mut current: Option<String> = None;
    for line in out.lines() {
        if current.is_none() {
            let mut parts = line.split(' ');
            let (Some(sha), Some(orig), Some(start), Some(count)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let (Ok(orig_start), Ok(start), Ok(count)) =
                (orig.parse(), start.parse(), count.parse())
            else {
                continue;
            };
            let committed = sha != NOT_COMMITTED;
            hunks.push(BlameHunk {
                start,
                count,
                orig_start,
                sha: committed.then(|| sha.to_string()),
            });
            if committed && !commits.contains_key(sha) {
                order.push(sha.to_string());
                commits.insert(
                    sha.to_string(),
                    BlameCommit {
                        sha: sha.to_string(),
                        author: String::new(),
                        email: String::new(),
                        at: 0,
                        summary: String::new(),
                        previous: None,
                    },
                );
            }
            current = Some(sha.to_string());
            continue;
        }
        let sha = current.clone().unwrap_or_default();
        if line.starts_with("filename ") {
            current = None;
            continue;
        }
        let Some(commit) = commits.get_mut(&sha) else {
            continue;
        };
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "author" => commit.author = value.to_string(),
            "author-mail" => {
                commit.email = value
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_string()
            }
            "author-time" => commit.at = value.parse().unwrap_or(0),
            "summary" => commit.summary = value.to_string(),
            "previous" => {
                if let Some((sha, path)) = value.split_once(' ') {
                    commit.previous = Some(BlamePrevious {
                        sha: sha.to_string(),
                        path: path.to_string(),
                    });
                }
            }
            _ => {}
        }
    }
    hunks.sort_by_key(|hunk| hunk.start);
    Blame {
        hunks,
        commits: order
            .into_iter()
            .filter_map(|sha| commits.remove(&sha))
            .collect(),
    }
}
