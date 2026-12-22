//! Files between a task's page here and the person's computer: what the
//! page downloads stays in a folder of the browser's own until the person
//! saves it there, and what they pick there for a file field is put here
//! for the page. Both folders are emptied when the browser starts.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::tabs::Scope;

/// One request's files, both ways: in base64 they still fit the 16 MB a
/// machine's channel carries in one request or answer.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// A finished download is still offered to a panel opened this soon after.
const RECENT: Duration = Duration::from_secs(10 * 60);

pub fn downloads(home: &Path) -> PathBuf {
    home.join(".dcc/browser/downloads")
}

pub fn uploads(home: &Path) -> PathBuf {
    home.join(".dcc/browser/uploads")
}

/// Both folders empty and private, for a browser that just started.
pub fn reset(home: &Path) {
    for folder in [downloads(home), uploads(home)] {
        let _ = std::fs::remove_dir_all(&folder);
        let _ = std::fs::create_dir_all(&folder);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700));
        }
    }
}

struct Download {
    scope: Option<Scope>,
    name: String,
    done: Option<(Instant, u64)>,
}

#[derive(Default)]
pub struct Downloads {
    by_id: HashMap<String, Download>,
}

impl Downloads {
    /// `Browser.downloadWillBegin`, for the tab that started it.
    pub fn begin(&mut self, id: &str, scope: Option<Scope>, suggested: &str) {
        self.by_id.insert(
            id.to_string(),
            Download {
                scope,
                name: file_name(suggested),
                done: None,
            },
        );
    }

    /// `Browser.downloadProgress`: once it completed, its tab and what the
    /// panel offers.
    pub fn progress(&mut self, id: &str, state: &str, bytes: u64) -> Option<(Scope, Value)> {
        let download = self.by_id.get_mut(id)?;
        match state {
            "completed" => {
                download.done = Some((Instant::now(), bytes));
                Some((download.scope.clone()?, offer(id, download)))
            }
            "canceled" => {
                self.by_id.remove(id);
                None
            }
            _ => None,
        }
    }

    /// The tab's downloads that finished a moment ago.
    pub fn recent(&self, scope: &Scope) -> Vec<Value> {
        self.by_id
            .iter()
            .filter(|(_, download)| download.scope.as_ref() == Some(scope))
            .filter(|(_, download)| download.done.is_some_and(|(at, _)| at.elapsed() < RECENT))
            .map(|(id, download)| offer(id, download))
            .collect()
    }

    /// A finished download's name and where it is.
    pub fn file(&self, home: &Path, id: &str) -> Option<(String, PathBuf)> {
        let download = self.by_id.get(id)?;
        download.done?;
        // The browser names the file by its id (`allowAndName`).
        let safe = id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        safe.then(|| (download.name.clone(), downloads(home).join(id)))
    }

    pub fn clear(&mut self) {
        self.by_id.clear();
    }
}

fn offer(id: &str, download: &Download) -> Value {
    json!({ "id": id, "name": download.name, "size": download.done.map(|(_, bytes)| bytes) })
}

/// A name the person's computer can save: its last part, never a path, with
/// its extension (the file is opened by it).
pub fn file_name(suggested: &str) -> String {
    let name = suggested
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>();
    if name.is_empty() {
        "download".to_string()
    } else {
        name
    }
}

/// Puts the person's files in a folder of their own here, under their own
/// names (the page reads them), and gives their paths.
pub fn store(home: &Path, files: &[(String, Vec<u8>)]) -> std::io::Result<Vec<PathBuf>> {
    let folder = uploads(home).join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&folder)?;
    let mut paths = Vec::new();
    let mut taken = std::collections::HashSet::new();
    for (name, bytes) in files {
        let mut name = file_name(name);
        // Two files with one name both reach the page.
        while !taken.insert(name.clone()) {
            name = format!("1-{name}");
        }
        let path = folder.join(&name);
        std::fs::write(&path, bytes)?;
        paths.push(path);
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_keeps_its_name_and_reaches_only_its_tab() {
        let scope: Scope = ("w".into(), "s".into());
        let mut downloads = Downloads::default();
        downloads.begin("g-1", Some(scope.clone()), "../relatorio.csv");
        assert!(downloads.recent(&scope).is_empty());
        let (to, offer) = downloads.progress("g-1", "completed", 12).unwrap();
        assert_eq!(to, scope);
        assert_eq!(offer["name"], "relatorio.csv");
        assert_eq!(offer["size"], 12);
        assert_eq!(downloads.recent(&scope).len(), 1);
        assert!(downloads.recent(&("w".into(), "other".into())).is_empty());
        let home = Path::new("/home/x");
        assert_eq!(
            downloads.file(home, "g-1").unwrap().1,
            home.join(".dcc/browser/downloads/g-1")
        );
        assert!(downloads.file(home, "../g-1").is_none());
    }

    #[test]
    fn a_file_name_is_never_a_path() {
        assert_eq!(file_name("a/b/../c.json"), "c.json");
        assert_eq!(file_name("..\\x.pdf"), "x.pdf");
        assert_eq!(file_name(".env"), "env");
        assert_eq!(file_name(""), "download");
    }

    #[test]
    fn the_persons_files_keep_their_names() {
        let home = std::env::temp_dir().join(format!("dcc-files-{}", uuid::Uuid::new_v4()));
        let paths = store(
            &home,
            &[
                ("dados.json".into(), b"{}".to_vec()),
                ("dados.json".into(), b"[]".to_vec()),
            ],
        )
        .unwrap();
        assert!(paths[0].ends_with("dados.json"));
        assert!(paths[1].ends_with("1-dados.json"));
        assert_eq!(std::fs::read(&paths[1]).unwrap(), b"[]");
        assert!(paths[0].starts_with(uploads(&home)));
        let _ = std::fs::remove_dir_all(home);
    }
}
