//! A cloned tree is published only if every link in it stays inside the
//! worktree once it sits there: an absolute link (or one climbing out)
//! would let the task write into the project's own checkout.

use std::path::{Component, Path, PathBuf};
use std::time::Instant;

/// Caches that belong to the checkout's own builds.
const CACHES: &[&str] = &[".cache", ".vite"];

pub(super) enum Problem {
    Unsafe(String),
    TooSlow,
    Failed(std::io::Error),
}

/// Walks `copy` (to be published at `target`) without following links.
pub(super) fn check(
    copy: &Path,
    target: &Path,
    root: &Path,
    until: Instant,
) -> Result<(), Problem> {
    let mut pending = vec![PathBuf::new()];
    let mut seen = 0usize;
    while let Some(relative) = pending.pop() {
        let entries = std::fs::read_dir(copy.join(&relative)).map_err(Problem::Failed)?;
        for entry in entries {
            let entry = entry.map_err(Problem::Failed)?;
            seen += 1;
            if seen.is_multiple_of(2048) && Instant::now() > until {
                return Err(Problem::TooSlow);
            }
            let kind = entry.file_type().map_err(Problem::Failed)?;
            let path = relative.join(entry.file_name());
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_symlink() {
                let link = std::fs::read_link(entry.path()).map_err(Problem::Failed)?;
                let at = target.join(&path);
                if !stays_inside(&at, &link, root) {
                    return Err(Problem::Unsafe(format!(
                        "{} -> {}",
                        at.display(),
                        link.display()
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Where `link`, sitting at `at`, points, worked out on the names alone.
pub(super) fn stays_inside(at: &Path, link: &Path, root: &Path) -> bool {
    if link.is_absolute() {
        return false;
    }
    // `a/../b` resolves differently when `a` is itself a link.
    let mut named = false;
    for part in link.components() {
        match part {
            Component::Normal(_) => named = true,
            Component::ParentDir if named => return false,
            Component::ParentDir | Component::CurDir => {}
            _ => return false,
        }
    }
    let Some(folder) = at.parent() else {
        return false;
    };
    let mut resolved = folder.to_path_buf();
    for part in link.components() {
        match part {
            Component::ParentDir => {
                if !resolved.pop() {
                    return false;
                }
            }
            Component::Normal(name) => resolved.push(name),
            _ => {}
        }
    }
    resolved.starts_with(root) && resolved != root
}

pub(super) fn drop_caches(copy: &Path) {
    for cache in CACHES {
        let path = copy.join(cache);
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}
