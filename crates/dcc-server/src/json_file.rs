//! A small state file written whole: a temporary file and a rename, so a
//! reader or a crash never finds half of it.

use std::path::Path;

pub fn write<T: serde::Serialize>(path: &Path, value: &T) {
    let Ok(raw) = serde_json::to_string(value) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let written = std::fs::write(&temporary, raw).and_then(|()| std::fs::rename(&temporary, path));
    if let Err(error) = written {
        eprintln!("[DCC] {} not written: {error}", path.display());
        let _ = std::fs::remove_file(&temporary);
    }
}
