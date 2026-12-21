//! `~/.dcc/always-on/`: the list (`list.json`) and, for each item that has
//! one, its AWS access (`<id>/aws/config` and `credentials`). All of it only
//! this user reads; the access goes with its item.

use std::path::{Path, PathBuf};

use dcc_infra::always_on::aws_profile::{Access, Lasts};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub name: String,
    pub command: String,
    pub port: u16,
    /// Turned on by the person: it comes back with the machine.
    pub on: bool,
    /// The AWS access sent for it, as the person knows it.
    #[serde(default)]
    pub access: Option<AccessKept>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessKept {
    pub label: String,
    pub lasts: Lasts,
    /// The profile the files are for: a command that names none uses it.
    pub profile: String,
}

pub struct Store {
    dir: PathBuf,
}

/// Creates `path` with nobody else able to read it, whole or not at all.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let partial = path.with_extension("partial");
    let _ = std::fs::remove_file(&partial);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&partial)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(partial, path)
}

pub fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn list(&self) -> Vec<Item> {
        let path = self.dir.join("list.json");
        let Ok(bytes) = std::fs::read(&path) else {
            return Vec::new();
        };
        serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            // Kept aside, never written over: it holds the person's commands.
            eprintln!("[DCC][always-on] {}: {error}", path.display());
            let _ = std::fs::rename(&path, path.with_extension("broken.json"));
            Vec::new()
        })
    }

    pub fn save(&self, items: &[Item]) -> Result<(), String> {
        let text = serde_json::to_string_pretty(items).map_err(|error| error.to_string())?;
        private_dir(&self.dir)
            .and_then(|()| write_private(&self.dir.join("list.json"), &text))
            .map_err(|error| format!("Não deu para guardar nesta máquina: {error}"))
    }

    fn aws_dir(&self, id: &str) -> PathBuf {
        self.dir.join(id).join("aws")
    }

    pub fn save_access(&self, id: &str, access: &Access) -> Result<(), String> {
        let dir = self.aws_dir(id);
        private_dir(&self.dir)
            .and_then(|()| private_dir(&self.dir.join(id)))
            .and_then(|()| private_dir(&dir))
            .and_then(|()| write_private(&dir.join("config"), &access.config))
            .and_then(|()| write_private(&dir.join("credentials"), &access.credentials))
            .map_err(|error| format!("Não deu para guardar o acesso nesta máquina: {error}"))
    }

    /// The access's files, when the item has them.
    pub fn access_files(&self, id: &str) -> Option<(PathBuf, PathBuf)> {
        let dir = self.aws_dir(id);
        let files = (dir.join("config"), dir.join("credentials"));
        (files.0.is_file() && files.1.is_file()).then_some(files)
    }

    /// What was kept for an item that is gone.
    pub fn forget(&self, id: &str) {
        let _ = std::fs::remove_dir_all(self.dir.join(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_and_the_access_are_only_this_users() {
        let home = tempfile::tempdir().unwrap();
        let store = Store::new(home.path().join("always-on"));
        assert!(store.list().is_empty() && store.access_files("a").is_none());
        let item = Item {
            id: "a".into(),
            name: "Banco".into(),
            command: "aws ssm".into(),
            port: 5544,
            on: true,
            access: None,
        };
        store.save(std::slice::from_ref(&item)).unwrap();
        assert_eq!(store.list(), [item]);
        store
            .save_access(
                "a",
                &Access {
                    config: "[default]".into(),
                    credentials: "secret".into(),
                    label: "x".into(),
                    lasts: Lasts::Key,
                    profile: "default".into(),
                },
            )
            .unwrap();
        let (_, credentials) = store.access_files("a").unwrap();
        #[cfg(unix)]
        for path in [credentials.clone(), home.path().join("always-on/list.json")] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", path.display());
        }
        store.forget("a");
        assert!(!credentials.exists());
    }

    #[test]
    fn a_broken_list_is_kept_aside() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("list.json"), "{").unwrap();
        let store = Store::new(home.path().to_path_buf());
        assert!(store.list().is_empty());
        assert!(home.path().join("list.broken.json").exists());
    }
}
