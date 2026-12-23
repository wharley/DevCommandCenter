//! A file a message attached in a task on a machine, for this Mac to show:
//! the prompt names the machine's copy, which is read from there once and
//! kept in the temp folder (the system cleans it; it is read again then).

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use base64::Engine as _;

use super::desktop_api::{DesktopApi, encode};

/// Where this Mac keeps `path` of `machine`, under its own name.
fn kept_at(machine: &str, path: &str) -> Option<PathBuf> {
    let name = Path::new(path).file_name()?;
    let mut hasher = DefaultHasher::new();
    (machine, path).hash(&mut hasher);
    let folder = format!("dcc-machine-files/{:016x}", hasher.finish());
    Some(std::env::temp_dir().join(folder).join(name))
}

/// The files this Mac sent, by machine and path there: a message shows its
/// own, whatever its size, for as long as the app is open.
static SENT: RwLock<BTreeMap<(String, String), PathBuf>> = RwLock::new(BTreeMap::new());

pub fn sent(machine: &str, path: &str, file: &str) {
    if let Ok(mut sent) = SENT.write() {
        sent.insert((machine.into(), path.into()), file.into());
    }
}

fn own(machine: &str, path: &str) -> Option<PathBuf> {
    let sent = SENT.read().ok()?;
    sent.get(&(machine.into(), path.into()))
        .filter(|file| file.is_file())
        .cloned()
}

/// The file here, read from the machine when it is not yet. `None` when the
/// machine no longer has it or it is nothing a message shows.
pub fn fetch(api: &DesktopApi, session: &str, path: &str) -> Option<PathBuf> {
    if let Some(file) = own(api.machine()?, path) {
        return Some(file);
    }
    let kept = kept_at(api.machine()?, path)?;
    if kept.is_file() {
        return Some(kept);
    }
    let answer = api
        .get(&format!(
            "/api/v1/mobile/sessions/{}/attachment?path={}",
            encode(session),
            encode(path)
        ))
        .ok()?;
    let (_, data) = answer.get("dataUrl")?.as_str()?.split_once(";base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    std::fs::create_dir_all(kept.parent()?).ok()?;
    // Whole or not at all: a half-written image would show as broken.
    let partial = kept.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
    std::fs::write(&partial, bytes).ok()?;
    std::fs::rename(&partial, &kept).ok()?;
    Some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machines_file_keeps_its_name_and_never_meets_anothers() {
        let one = kept_at("m-1", "/tmp/dcc_file_1/voz.opus").unwrap();
        assert!(one.ends_with("voz.opus"));
        assert_ne!(one, kept_at("m-2", "/tmp/dcc_file_1/voz.opus").unwrap());
        assert_ne!(one, kept_at("m-1", "/tmp/dcc_file_2/voz.opus").unwrap());
        assert_eq!(one, kept_at("m-1", "/tmp/dcc_file_1/voz.opus").unwrap());
    }
}
