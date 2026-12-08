//! `%D` with `--decorate=full`, and the record format the log and a commit
//! share.

use dcc_core::domain::git_history::{GitRef, GitRefKind, LogCommit};

/// `%x1e` ends a record, `%x00` splits its fields.
pub(super) const RECORD: &str = "--format=%H%x00%P%x00%an%x00%ae%x00%at%x00%D%x00%s%x1e";

/// `HEAD -> refs/heads/main, refs/remotes/origin/main, tag: refs/tags/v1`
pub(super) fn parse_refs(decoration: &str) -> Vec<GitRef> {
    let mut refs = Vec::new();
    for part in decoration
        .split(", ")
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        if let Some(branch) = part.strip_prefix("HEAD -> ") {
            let name = branch.strip_prefix("refs/heads/").unwrap_or(branch);
            refs.push(GitRef {
                name: name.to_string(),
                kind: GitRefKind::Head,
            });
        } else if part == "HEAD" {
            refs.push(GitRef {
                name: "HEAD".to_string(),
                kind: GitRefKind::Head,
            });
        } else if let Some(tag) = part.strip_prefix("tag: ") {
            refs.push(GitRef {
                name: tag.strip_prefix("refs/tags/").unwrap_or(tag).to_string(),
                kind: GitRefKind::Tag,
            });
        } else if let Some(branch) = part.strip_prefix("refs/heads/") {
            refs.push(GitRef {
                name: branch.to_string(),
                kind: GitRefKind::Branch,
            });
        } else if let Some(remote) = part.strip_prefix("refs/remotes/") {
            // `origin/HEAD` only points at another remote branch.
            if !remote.ends_with("/HEAD") {
                refs.push(GitRef {
                    name: remote.to_string(),
                    kind: GitRefKind::Remote,
                });
            }
        }
    }
    refs
}

/// One `RECORD`, already split from the others.
pub(super) fn parse_record(record: &str) -> Option<LogCommit> {
    let record = record.trim_start_matches('\n');
    if record.is_empty() {
        return None;
    }
    let mut fields = record.split('\0');
    let sha = fields.next()?.trim().to_string();
    let parents = fields
        .next()?
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let author = fields.next()?.to_string();
    let email = fields.next()?.to_string();
    let at = fields.next()?.trim().parse().unwrap_or(0);
    let refs = parse_refs(fields.next()?);
    let subject = fields.next().unwrap_or_default().trim_end().to_string();
    (!sha.is_empty()).then_some(LogCommit {
        sha,
        parents,
        author,
        email,
        at,
        subject,
        refs,
    })
}

/// Every record of a `RECORD` log.
pub(super) fn parse_records(out: &[u8]) -> Vec<LogCommit> {
    String::from_utf8_lossy(out)
        .split('\u{1e}')
        .filter_map(parse_record)
        .collect()
}
