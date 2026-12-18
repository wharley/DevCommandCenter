//! A3: a new worktree starts with the source checkout's `node_modules`.
//!
//! From the project's checkout, else from another worktree of the project
//! (`sources`). Only when every lockfile matches byte for byte, as a
//! copy-on-write clone (APFS `clonefile` on macOS, `cp --reflink=always` on
//! Linux): a clone costs no disk until a file changes. A Linux disk that
//! cannot clone (ext4, the usual one on a server) gets a full copy (`copy`);
//! a Mac volume that cannot gets nothing.
//!
//! Runs after the task exists and never fails it. The tree is cloned into a
//! staging folder next to the worktree, checked (no link may point outside
//! the worktree), and published with an exclusive rename: whatever the
//! agent installed meanwhile wins, nothing is ever replaced.

#[cfg(any(target_os = "linux", all(unix, test)))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod copy;
mod links;
mod lockfiles;
mod platform;
mod sources;
#[cfg(test)]
mod tests;

pub use sources::plan_any;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use dcc_core::domain::dependency_clone::{CloneKind, SkipReason};

/// The whole clone, check and publish; a full copy has its own (`copy`).
pub const DEADLINE: Duration = Duration::from_secs(30);
const NODE_MODULES: &str = "node_modules";
const STAGING_PREFIX: &str = ".dcc-deps-";
/// A staging folder this old was left by a run that died.
const STALE_STAGING: Duration = Duration::from_secs(60 * 60);
/// More package folders than this is a repository of fixtures, not of packages.
const MAX_FOLDERS: usize = 200;

/// What to do for a new worktree.
#[derive(Debug, PartialEq, Eq)]
pub enum Planned {
    /// Nothing to clone (no `node_modules`, already there, no lockfile…):
    /// nothing is shown either.
    Nothing,
    /// Would apply, but won't: said once on the rail.
    Skip(SkipReason, Option<String>),
    Clone(ClonePlan),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClonePlan {
    pub source: PathBuf,
    pub worktree: PathBuf,
    /// Package folders, relative, the root as `""`, shallowest first so a
    /// shared store is in place before the links into it.
    pub folders: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cloned {
    Ready {
        folders: usize,
        millis: u64,
        kind: CloneKind,
    },
    Skip(SkipReason),
    Nothing,
}

/// Cheap checks only: git listings, stats, and reading the lockfiles.
pub fn plan(source: &Path, worktree: &Path) -> Planned {
    if !cfg!(any(target_os = "macos", target_os = "linux")) {
        return Planned::Nothing;
    }
    let Ok(packages) = tracked(worktree, &["package.json"]) else {
        return Planned::Nothing;
    };
    let mut folders: Vec<String> = packages
        .iter()
        .map(|path| parent_folder(path))
        .filter(|folder| {
            let from = source.join(folder).join(NODE_MODULES);
            let to = worktree.join(folder).join(NODE_MODULES);
            std::fs::symlink_metadata(&from).is_ok_and(|meta| meta.is_dir())
                && std::fs::symlink_metadata(&to).is_err()
        })
        .collect();
    folders.sort();
    folders.dedup();
    if folders.is_empty() || folders.len() > MAX_FOLDERS {
        return Planned::Nothing;
    }
    let folders = ignored(worktree, folders);
    if folders.is_empty() {
        return Planned::Nothing;
    }
    match lockfiles::compare(source, worktree) {
        lockfiles::Compared::Same => {}
        lockfiles::Compared::Changed(file) => {
            return Planned::Skip(SkipReason::LockfileChanged, Some(file))
        }
        lockfiles::Compared::Unknown => return Planned::Nothing,
    }
    let first = source.join(&folders[0]).join(NODE_MODULES);
    if !platform::same_device(&first, worktree) {
        return Planned::Skip(SkipReason::OtherDisk, None);
    }
    let mut folders = folders;
    folders.sort_by_key(|folder| (depth(folder), folder.clone()));
    Planned::Clone(ClonePlan {
        source: source.to_path_buf(),
        worktree: worktree.to_path_buf(),
        folders,
    })
}

/// Clones, checks and publishes; best effort, `deadline` from now.
pub fn clone(plan: &ClonePlan, deadline: Duration) -> Cloned {
    let started = Instant::now();
    let until = started + deadline;
    let Some(parent) = plan.worktree.parent() else {
        return Cloned::Nothing;
    };
    remove_stale_staging(parent);
    let staging = parent.join(format!("{STAGING_PREFIX}{}", uuid::Uuid::new_v4().simple()));
    if std::fs::create_dir(&staging).is_err() {
        return Cloned::Nothing;
    }
    let outcome = clone_into(plan, &staging, started, until);
    if let Err(error) = std::fs::remove_dir_all(&staging) {
        eprintln!(
            "[dcc] dependencies: staging left at {}: {error}",
            staging.display()
        );
    }
    outcome
}

fn clone_into(plan: &ClonePlan, staging: &Path, started: Instant, until: Instant) -> Cloned {
    let mut staged = Vec::new();
    #[cfg(target_os = "linux")]
    let mut until = until;
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut kind = if cfg!(target_os = "macos") {
        CloneKind::Apfs
    } else {
        CloneKind::Reflink
    };
    #[cfg(target_os = "linux")]
    let mut turn = None;
    for (index, folder) in plan.folders.iter().enumerate() {
        if Instant::now() > until {
            return Cloned::Skip(SkipReason::TooSlow);
        }
        let from = plan.source.join(folder).join(NODE_MODULES);
        let copy = staging.join(index.to_string());
        match platform::clone_tree(&from, &copy) {
            Ok(()) => {}
            Err(platform::CloneError::OtherDisk) => return Cloned::Skip(SkipReason::OtherDisk),
            #[cfg(target_os = "linux")]
            Err(platform::CloneError::Unsupported) => {
                if turn.is_none() {
                    kind = CloneKind::Copy;
                    until = started + copy::DEADLINE;
                    turn = Some(copy::turn());
                }
                match copy::tree(&from, &copy, until) {
                    Ok(()) => {}
                    Err(copy::Problem::NoSpace) => return Cloned::Skip(SkipReason::NoSpace),
                    Err(copy::Problem::TooSlow) => return Cloned::Skip(SkipReason::TooSlow),
                    Err(copy::Problem::Failed(error)) => {
                        eprintln!("[dcc] dependencies: {} not copied: {error}", from.display());
                        return Cloned::Nothing;
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            Err(platform::CloneError::Unsupported) => return Cloned::Nothing,
            Err(platform::CloneError::Failed(error)) => {
                eprintln!("[dcc] dependencies: {} not cloned: {error}", from.display());
                return Cloned::Nothing;
            }
        }
        let target = plan.worktree.join(folder).join(NODE_MODULES);
        match links::check(&copy, &target, &plan.worktree, until) {
            Ok(()) => {}
            Err(links::Problem::Unsafe(link)) => {
                eprintln!("[dcc] dependencies: link leaves the worktree: {link}");
                return Cloned::Skip(SkipReason::UnsafeLinks);
            }
            Err(links::Problem::TooSlow) => return Cloned::Skip(SkipReason::TooSlow),
            Err(links::Problem::Failed(error)) => {
                eprintln!(
                    "[dcc] dependencies: {} not checked: {error}",
                    copy.display()
                );
                return Cloned::Nothing;
            }
        }
        links::drop_caches(&copy);
        staged.push((copy, target));
    }
    if Instant::now() > until {
        return Cloned::Skip(SkipReason::TooSlow);
    }
    let mut published = 0;
    for (copy, target) in staged {
        match platform::rename_exclusive(&copy, &target) {
            Ok(true) => published += 1,
            // The agent installed first: its folder stays.
            Ok(false) => {}
            Err(error) => {
                eprintln!(
                    "[dcc] dependencies: {} not published: {error}",
                    target.display()
                );
            }
        }
    }
    if published == 0 {
        return Cloned::Nothing;
    }
    Cloned::Ready {
        folders: published,
        millis: started.elapsed().as_millis() as u64,
        kind,
    }
}

/// Tracked files with one of these names, anywhere, as repository paths.
fn tracked(root: &Path, names: &[&str]) -> Result<Vec<String>, String> {
    let mut args = vec!["ls-files".to_string(), "-z".to_string(), "--".to_string()];
    for name in names {
        args.push((*name).to_string());
        args.push(format!(":(glob)**/{name}"));
    }
    let listing = crate::git_command::run_git_stdout_in_dir(
        args,
        Some(root),
        crate::git_command::GIT_LOCAL_TIMEOUT,
        "failed to list tracked files",
    )?;
    let mut paths: Vec<String> = listing
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect();
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// The folders whose `node_modules` git ignores in the worktree: never put
/// anything git would offer to commit.
fn ignored(worktree: &Path, folders: Vec<String>) -> Vec<String> {
    let paths: Vec<String> = folders.iter().map(|folder| module_path(folder)).collect();
    let Ok(mut child) = Command::new("git")
        .args(["check-ignore", "--stdin", "-z"])
        .current_dir(worktree)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let mut input = paths.join("\0");
        input.push('\0');
        let _ = stdin.write_all(input.as_bytes());
    }
    let Ok(output) = child.wait_with_output() else {
        return Vec::new();
    };
    let listed: Vec<&str> = std::str::from_utf8(&output.stdout)
        .unwrap_or_default()
        .split('\0')
        .collect();
    folders
        .into_iter()
        .filter(|folder| listed.contains(&module_path(folder).as_str()))
        .collect()
}

/// With the trailing slash: the folder doesn't exist in the worktree yet,
/// and a `node_modules/` rule only matches what git knows is a folder.
fn module_path(folder: &str) -> String {
    if folder.is_empty() {
        format!("{NODE_MODULES}/")
    } else {
        format!("{folder}/{NODE_MODULES}/")
    }
}

fn parent_folder(path: &str) -> String {
    path.rsplit_once('/')
        .map(|(folder, _)| folder.to_string())
        .unwrap_or_default()
}

fn depth(folder: &str) -> usize {
    if folder.is_empty() {
        0
    } else {
        folder.matches('/').count() + 1
    }
}

fn remove_stale_staging(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let stale = entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX)
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age > STALE_STAGING);
        if stale {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
