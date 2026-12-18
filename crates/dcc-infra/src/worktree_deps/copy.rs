//! The full copy of a tree, for a machine whose disk cannot clone (ext4,
//! the usual one on a server): the same folder of its own per task, paid
//! for in seconds and disk. Four files at a time (1.8 GB in 135 thousand
//! items: 8 s on the VPS, against 58 s one by one), one tree at a time, and
//! never when it would leave the disk short. Never by hard links: those
//! would let a task change the project's files.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Waiting for another copy, copying and checking.
pub(super) const DEADLINE: Duration = Duration::from_secs(4 * 60);
/// What the copy must leave free on the disk.
const KEEP_FREE: u64 = 10 * 1024 * 1024 * 1024;
const WORKERS: usize = 4;

pub(super) enum Problem {
    NoSpace,
    TooSlow,
    Failed(std::io::Error),
}

/// One copy at a time: a second task created meanwhile waits for its turn.
pub(super) fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Copies `from` into the new folder `to`, links kept as links.
pub(super) fn tree(from: &Path, to: &Path, until: Instant) -> Result<(), Problem> {
    let free = free_bytes(to.parent().unwrap_or(to)).map_err(Problem::Failed)?;
    tree_within(from, to, until, free.saturating_sub(KEEP_FREE))
}

fn tree_within(from: &Path, to: &Path, until: Instant, room: u64) -> Result<(), Problem> {
    let listed = list(from, until, room)?;
    std::fs::create_dir(to).map_err(Problem::Failed)?;
    for (folder, _) in &listed.folders {
        std::fs::create_dir(to.join(folder)).map_err(Problem::Failed)?;
    }
    for link in &listed.links {
        let points = std::fs::read_link(from.join(link)).map_err(Problem::Failed)?;
        std::os::unix::fs::symlink(points, to.join(link)).map_err(Problem::Failed)?;
    }
    copy_files(from, to, &listed.files, until)?;
    // Last: a folder that does not let itself be written would stop the copy.
    for (folder, mode) in listed.folders.iter().rev() {
        let mode = std::fs::Permissions::from_mode(*mode);
        std::fs::set_permissions(to.join(folder), mode).map_err(Problem::Failed)?;
    }
    Ok(())
}

/// What is in the tree, as paths inside it, parents first.
#[derive(Default)]
struct Listed {
    folders: Vec<(PathBuf, u32)>,
    files: Vec<PathBuf>,
    links: Vec<PathBuf>,
}

fn list(from: &Path, until: Instant, room: u64) -> Result<Listed, Problem> {
    let mut listed = Listed::default();
    let mut bytes = 0u64;
    let mut pending = vec![PathBuf::new()];
    while let Some(folder) = pending.pop() {
        if Instant::now() > until {
            return Err(Problem::TooSlow);
        }
        for entry in std::fs::read_dir(from.join(&folder)).map_err(Problem::Failed)? {
            let entry = entry.map_err(Problem::Failed)?;
            // Of the entry itself, never of what a link points to.
            let meta = entry.metadata().map_err(Problem::Failed)?;
            let path = folder.join(entry.file_name());
            bytes += meta.blocks() * 512;
            if meta.is_dir() {
                listed.folders.push((path.clone(), meta.mode() & 0o7777));
                pending.push(path);
            } else if meta.is_symlink() {
                listed.links.push(path);
            } else if meta.is_file() {
                listed.files.push(path);
            }
        }
        if bytes > room {
            return Err(Problem::NoSpace);
        }
    }
    Ok(listed)
}

fn copy_files(from: &Path, to: &Path, files: &[PathBuf], until: Instant) -> Result<(), Problem> {
    let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let work = || {
        while !stop.load(Ordering::Relaxed) {
            let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) else {
                return Ok(());
            };
            let copied = if Instant::now() > until {
                Err(Problem::TooSlow)
            } else {
                copy_file(&from.join(file), &to.join(file)).map_err(Problem::Failed)
            };
            if copied.is_err() {
                stop.store(true, Ordering::Relaxed);
                return copied;
            }
        }
        Ok(())
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| Err(Problem::Failed(std::io::Error::other("copy worker"))))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .collect()
    })
}

/// Content, mode and time: the build tools compare the last one.
fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = File::open(from)?;
    let meta = source.metadata()?;
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)?;
    std::io::copy(&mut source, &mut copy)?;
    copy.set_permissions(meta.permissions())?;
    copy.set_modified(meta.modified()?)
}

fn free_bytes(folder: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: a valid NUL-terminated path and room for the answer.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `statvfs` answered 0, so it filled the struct.
    let stat = unsafe { stat.assume_init() };
    Ok(stat.f_bavail as u64 * stat.f_frsize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("node_modules");
        for n in 0..50 {
            let package = from.join(format!("package-{n}/lib"));
            std::fs::create_dir_all(&package).unwrap();
            std::fs::write(package.join("index.js"), format!("module.exports = {n}")).unwrap();
        }
        (dir, from)
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    #[test]
    fn the_copy_is_the_same_tree_with_files_of_its_own() {
        let (dir, from) = installed();
        let tool = from.join("package-1/lib/index.js");
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o555)).unwrap();
        let day = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        File::open(&tool).unwrap().set_modified(day).unwrap();
        std::os::unix::fs::symlink("package-1/lib/index.js", from.join("tool")).unwrap();
        std::os::unix::fs::symlink("gone", from.join("broken")).unwrap();
        let closed = from.join("package-2/lib");
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o555)).unwrap();

        let to = dir.path().join("copy");
        assert!(tree(&from, &to, soon()).is_ok());
        for n in 0..50 {
            let file = format!("package-{n}/lib/index.js");
            assert_eq!(
                std::fs::read(to.join(&file)).unwrap(),
                std::fs::read(from.join(&file)).unwrap()
            );
        }
        let copied = std::fs::metadata(to.join("package-1/lib/index.js")).unwrap();
        assert_eq!(copied.mode() & 0o777, 0o555);
        assert_eq!(copied.modified().unwrap(), day);
        assert_eq!(copied.nlink(), 1);
        assert_eq!(
            std::fs::read_link(to.join("tool")).unwrap(),
            Path::new("package-1/lib/index.js")
        );
        assert!(std::fs::read_link(to.join("broken")).is_ok());
        let mode = std::fs::metadata(to.join("package-2/lib")).unwrap().mode();
        assert_eq!(mode & 0o777, 0o555);
        // Changing the copy leaves the project's file alone.
        std::fs::write(to.join("package-3/lib/index.js"), "changed").unwrap();
        assert_eq!(
            std::fs::read_to_string(from.join("package-3/lib/index.js")).unwrap(),
            "module.exports = 3"
        );
        for folder in [&closed, &to.join("package-2/lib")] {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn a_short_disk_or_a_late_copy_stops_it() {
        let (dir, from) = installed();
        let to = dir.path().join("copy");
        assert!(matches!(
            tree_within(&from, &to, soon(), 4096),
            Err(Problem::NoSpace)
        ));
        assert!(!to.exists());
        let late = Instant::now() - Duration::from_secs(1);
        assert!(matches!(tree(&from, &to, late), Err(Problem::TooSlow)));
    }
}
