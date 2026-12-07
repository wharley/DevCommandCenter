//! The copy-on-write clone and the exclusive rename, per system.

use std::path::Path;

pub(super) enum CloneError {
    /// The volume can't clone (not APFS, no reflink): no copy at all.
    Unsupported,
    OtherDisk,
    Failed(String),
}

pub(super) fn same_device(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

#[cfg(unix)]
fn c_path(path: &Path) -> Result<std::ffi::CString, CloneError> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|error| CloneError::Failed(error.to_string()))
}

/// The whole tree in one call (Orca's lesson: never file by file).
/// `clonefile` refuses another volume, where `cp -c` silently copies.
/// `CLONE_NOFOLLOW` from `<sys/clonefile.h>` (not in `libc`).
#[cfg(target_os = "macos")]
const CLONE_NOFOLLOW: u32 = 0x0001;

#[cfg(target_os = "macos")]
pub(super) fn clone_tree(from: &Path, to: &Path) -> Result<(), CloneError> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    // SAFETY: both are valid NUL-terminated paths for the call's duration.
    let result = unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW) };
    if result == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    Err(match error.raw_os_error() {
        Some(libc::EXDEV) => CloneError::OtherDisk,
        Some(libc::ENOTSUP) => CloneError::Unsupported,
        _ => CloneError::Failed(error.to_string()),
    })
}

/// `cp --reflink=always`, after a one-file probe: on a file system
/// without reflinks `cp` would go on failing file by file.
#[cfg(target_os = "linux")]
pub(super) fn clone_tree(from: &Path, to: &Path) -> Result<(), CloneError> {
    let Some(parent) = to.parent() else {
        return Err(CloneError::Unsupported);
    };
    let probe_from = from.parent().map(|folder| folder.join("package.json"));
    let probe_to = parent.join(".probe");
    let probed = probe_from.is_some_and(|probe| {
        std::process::Command::new("cp")
            .arg("--reflink=always")
            .arg(&probe)
            .arg(&probe_to)
            .output()
            .is_ok_and(|output| output.status.success())
    });
    let _ = std::fs::remove_file(&probe_to);
    if !probed {
        return Err(CloneError::Unsupported);
    }
    let output = std::process::Command::new("cp")
        .args(["-a", "--reflink=always"])
        .arg(from)
        .arg(to)
        .output()
        .map_err(|error| CloneError::Failed(error.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(CloneError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn clone_tree(_from: &Path, _to: &Path) -> Result<(), CloneError> {
    Err(CloneError::Unsupported)
}

/// `Ok(false)` when `to` already exists: it is never replaced.
#[cfg(target_os = "macos")]
pub(super) fn rename_exclusive(from: &Path, to: &Path) -> std::io::Result<bool> {
    let (from, to) = (c_path(from).map_err(io)?, c_path(to).map_err(io)?);
    // SAFETY: both are valid NUL-terminated paths for the call's duration.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    exclusive_result(result)
}

#[cfg(target_os = "linux")]
pub(super) fn rename_exclusive(from: &Path, to: &Path) -> std::io::Result<bool> {
    let (from, to) = (c_path(from).map_err(io)?, c_path(to).map_err(io)?);
    // SAFETY: both are valid NUL-terminated paths for the call's duration.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    exclusive_result(result)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn rename_exclusive(_from: &Path, _to: &Path) -> std::io::Result<bool> {
    Ok(false)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn exclusive_result(result: libc::c_int) -> std::io::Result<bool> {
    if result == 0 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::EEXIST) || error.raw_os_error() == Some(libc::ENOTEMPTY) {
        Ok(false)
    } else {
        Err(error)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn io(error: CloneError) -> std::io::Error {
    match error {
        CloneError::Failed(text) => std::io::Error::other(text),
        _ => std::io::Error::other("invalid path"),
    }
}
