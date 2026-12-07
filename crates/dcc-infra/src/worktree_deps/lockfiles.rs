//! The clone is only right when the worktree would install the same tree:
//! every lockfile, in the checkout or the worktree, the same bytes in both.

use std::path::Path;

const NAMES: &[&str] = &[
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
];
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Compared {
    Same,
    /// The first that differs (or is on one side only).
    Changed(String),
    /// No lockfile, too large, unreadable: no clone, and nothing to say.
    Unknown,
}

pub(super) fn compare(source: &Path, worktree: &Path) -> Compared {
    let (Ok(mut files), Ok(theirs)) = (
        super::tracked(worktree, NAMES),
        super::tracked(source, NAMES),
    ) else {
        return Compared::Unknown;
    };
    files.extend(theirs);
    files.sort();
    files.dedup();
    if files.is_empty() {
        return Compared::Unknown;
    }
    let mut total = 0u64;
    for file in files {
        let ours = source.join(&file);
        let new = worktree.join(&file);
        let sizes = (
            std::fs::metadata(&ours).map(|meta| meta.len()),
            std::fs::metadata(&new).map(|meta| meta.len()),
        );
        let (Ok(size), Ok(new_size)) = sizes else {
            // Tracked on one side only, or deleted in the checkout.
            return Compared::Changed(file);
        };
        if size != new_size {
            return Compared::Changed(file);
        }
        total += size;
        if size > MAX_FILE_BYTES || total > MAX_TOTAL_BYTES {
            return Compared::Unknown;
        }
        match (std::fs::read(&ours), std::fs::read(&new)) {
            (Ok(a), Ok(b)) if a == b => {}
            (Ok(_), Ok(_)) => return Compared::Changed(file),
            _ => return Compared::Unknown,
        }
    }
    Compared::Same
}
