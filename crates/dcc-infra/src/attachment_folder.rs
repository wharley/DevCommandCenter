//! Where the files a prompt names are kept: `~/.dcc/attachments/<id>/<name>`,
//! which stays when the computer restarts (the temp folder is emptied then,
//! and the messages lost their pictures). `dcc-server`'s `uploads` keeps what
//! a paired computer sends in the same folder, and lets each one go with the
//! last conversation that names it.
//!
//! An `<id>` is the number in the name DCC gives a file (`dcc_img_<uuid>.png`,
//! `dcc_file_<uuid>/notas.md`), so one that a message names in the temp
//! folder is found here by that name ([`found`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use uuid::Uuid;

/// The folder. A development build, and with it every test, keeps its own in
/// the temp folder: what it saves is not the person's. None without a home
/// folder, or when its path has a space: providers read `@/path` only up to
/// one.
pub fn root() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        return Some(std::env::temp_dir().join("dcc-attachments-dev"));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let root = PathBuf::from(home).join(".dcc").join("attachments");
    let spaced = root.to_string_lossy().chars().any(char::is_whitespace);
    (root.is_absolute() && !spaced).then_some(root)
}

/// Writes `bytes` as `<id>/<name>` in `root`: whole, or not at all.
pub fn save_in(root: &Path, id: Uuid, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let dir = root.join(id.simple().to_string());
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    let coming = dir.join(".coming");
    let written = std::fs::write(&coming, bytes).and_then(|()| std::fs::rename(&coming, &path));
    if let Err(error) = written {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(error);
    }
    Ok(path)
}

/// The number DCC gave the file at `path`, and the name it goes by.
fn given(path: &Path) -> Option<(Uuid, &str)> {
    let name = path.file_name()?.to_str()?;
    let number = match name.strip_prefix("dcc_img_") {
        Some(rest) => rest.split('.').next()?,
        None => (path.parent()?.file_name()?.to_str()?).strip_prefix("dcc_file_")?,
    };
    Some((Uuid::parse_str(number).ok()?, name))
}

/// Where the file a message names is: its path, or the copy kept here once
/// the temp folder was emptied.
pub fn found(path: &Path) -> PathBuf {
    root().map_or_else(|| path.to_path_buf(), |root| found_in(&root, path))
}

pub fn found_in(root: &Path, path: &Path) -> PathBuf {
    if let Some((id, name)) = given(path).filter(|_| !path.is_file()) {
        let kept = root.join(id.simple().to_string()).join(name);
        if kept.is_file() {
            return kept;
        }
    }
    path.to_path_buf()
}

/// Copies here a file DCC saved in the temp folder and a message names,
/// before the next restart takes it.
pub fn bring_in(root: &Path, path: &Path) {
    let Some((id, name)) = given(path) else {
        return;
    };
    let dir = root.join(id.simple().to_string());
    if path.starts_with(root) || dir.exists() || !path.is_file() {
        return;
    }
    if let Err(error) = std::fs::read(path).and_then(|bytes| save_in(root, id, name, &bytes)) {
        eprintln!("[DCC] an attachment stayed in the temp folder: {error}");
    }
}

/// What `text` (a prompt, or a file with prompts in it) names.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Named {
    /// The folders here, by id.
    pub ids: BTreeSet<String>,
    /// The files DCC saved in the temp folder.
    pub temp: BTreeSet<PathBuf>,
}

pub fn named_in(text: &str) -> Named {
    static KEPT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"/attachments/([0-9a-f]{32})/").expect("a valid pattern"));
    static TEMP: LazyLock<Regex> = LazyLock::new(|| {
        const UUID: &str = "[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}";
        Regex::new(&format!(
            r#"@(/[^\s"\\]*?/(?:dcc_img_{UUID}\.(?:png|jpe?g|gif|webp)|dcc_file_{UUID}/[^\s"\\]+))"#
        ))
        .expect("a valid pattern")
    });
    let mut named = Named::default();
    for kept in KEPT.captures_iter(text) {
        named.ids.insert(kept[1].to_string());
    }
    for temp in TEMP.captures_iter(text) {
        let path = PathBuf::from(&temp[1]);
        if let Some((id, _)) = given(&path) {
            named.ids.insert(id.simple().to_string());
            named.temp.insert(path);
        }
    }
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "b7e9161d-d13b-4cb6-b997-a3cd1e4f3e24";

    fn id() -> Uuid {
        Uuid::parse_str(ID).unwrap()
    }

    #[test]
    fn a_message_finds_its_picture_after_the_temp_folder_is_emptied() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("attachments");
        let temp = dir.path().join("T");
        std::fs::create_dir_all(temp.join(format!("dcc_file_{ID}"))).unwrap();
        for name in [
            format!("dcc_img_{ID}.png"),
            format!("dcc_file_{ID}/notas.md"),
        ] {
            let path = temp.join(name);
            std::fs::write(&path, b"mine").unwrap();
            assert_eq!(found_in(&root, &path), path, "still where it was");
            bring_in(&root, &path);
            std::fs::remove_file(&path).unwrap();
            let kept = found_in(&root, &path);
            assert!(kept.starts_with(&root), "{kept:?}");
            assert_eq!(std::fs::read(kept).unwrap(), b"mine");
            std::fs::remove_dir_all(&root).unwrap();
            assert_eq!(found_in(&root, &path), path, "gone from both");
        }
        // A file of the person's own is only ever where it is.
        let own = dir.path().join("shot.png");
        assert_eq!(found_in(&root, &own), own);
    }

    #[test]
    fn a_picture_brought_in_once_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("attachments");
        let kept = save_in(&root, id(), &format!("dcc_img_{ID}.png"), b"first").unwrap();
        let temp = dir.path().join(format!("dcc_img_{ID}.png"));
        std::fs::write(&temp, b"other").unwrap();
        bring_in(&root, &temp);
        assert_eq!(std::fs::read(&kept).unwrap(), b"first");
        let alone = std::fs::read_dir(kept.parent().unwrap()).unwrap().count();
        assert_eq!(alone, 1, "nothing half-written stays");
    }

    #[test]
    fn a_prompt_says_which_files_it_names() {
        let simple = id().simple().to_string();
        let kept = named_in(&format!(
            "veja @/home/eu/.dcc/attachments/{simple}/a.mov agora"
        ));
        assert_eq!(kept.ids, BTreeSet::from([simple.clone()]));
        assert!(kept.temp.is_empty());
        // As an event keeps it: the text goes on in the same JSON string.
        let temp = named_in(&format!(
            r#"{{"prompt":"@/var/T/dcc_img_{ID}.pngNesse\n@/tmp/dcc_file_{ID}/a.md"}}"#
        ));
        assert_eq!(temp.ids, BTreeSet::from([simple]));
        assert_eq!(
            temp.temp,
            BTreeSet::from([
                PathBuf::from(format!("/var/T/dcc_img_{ID}.png")),
                PathBuf::from(format!("/tmp/dcc_file_{ID}/a.md")),
            ])
        );
        assert_eq!(named_in("sem anexo, só dcc_img_1.png"), Named::default());
    }
}
