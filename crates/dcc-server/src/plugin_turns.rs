//! What one turn of a host (Claude Code, Codex) changed, for the hooks of the
//! DCC plugin (`plugin_hooks`). When the person sends a prompt, a picture of
//! what is not committed (each path with a fingerprint of its content, and
//! HEAD) is kept for the session; when the turn ends, what differs from it is
//! what the turn touched. Changes the person had before the turn do not count
//! against it, and a commit made during the turn does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::plugin_rules::uncommitted;

/// A file larger than this is told apart by size and time, not content.
const MAX_HASHED_BYTES: u64 = 8 * 1024 * 1024;
/// A session's picture is gone after this long.
const KEEP_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TurnSnapshot {
    /// The turn's own id, for memory to keep its prompt once.
    pub turn: String,
    pub prompt: String,
    pub checkout: String,
    #[serde(default)]
    pub head: Option<String>,
    /// Every path not committed then, with its fingerprint.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
}

pub fn take(checkout: &str, prompt: &str) -> TurnSnapshot {
    TurnSnapshot {
        turn: uuid::Uuid::new_v4().to_string(),
        prompt: prompt.to_string(),
        checkout: checkout.to_string(),
        head: head(checkout),
        files: fingerprints(checkout),
    }
}

/// What the turn touched and what is there now, `(touched, present)`, as
/// paths of the checkout. Out of the checkout the picture was taken in, it
/// knows nothing: everything not committed is both.
pub fn changes(snapshot: &TurnSnapshot, checkout: &str) -> (Vec<String>, Vec<String>) {
    if snapshot.checkout != checkout {
        let present = uncommitted(checkout);
        return (present.clone(), present);
    }
    let now = fingerprints(checkout);
    let mut touched: BTreeSet<String> = now
        .iter()
        .filter(|(path, print)| snapshot.files.get(*path) != Some(*print))
        .map(|(path, _)| path.clone())
        .collect();
    // Put back as it was, or committed: the turn touched it either way.
    touched.extend(
        snapshot
            .files
            .keys()
            .filter(|path| !now.contains_key(*path))
            .cloned(),
    );
    let mut present: BTreeSet<String> = now.into_keys().collect();
    if let (Some(before), Some(after)) = (snapshot.head.as_deref(), head(checkout)) {
        if before != after {
            let committed = committed_between(checkout, before, &after);
            touched.extend(committed.iter().cloned());
            present.extend(committed);
        }
    }
    (touched.into_iter().collect(), present.into_iter().collect())
}

/// Where the pictures are kept, one file per session.
pub fn state_dir() -> PathBuf {
    crate::daemon_client::default_app_data_dir().join("plugin-turns")
}

pub fn save(dir: &Path, session: &str, snapshot: &TurnSnapshot) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    prune(dir);
    let text = serde_json::to_vec(snapshot).map_err(std::io::Error::other)?;
    let path = file_of(dir, session);
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, text)?;
    std::fs::rename(partial, path)
}

pub fn load(dir: &Path, session: &str) -> Option<TurnSnapshot> {
    serde_json::from_slice(&std::fs::read(file_of(dir, session)).ok()?).ok()
}

/// Whether the hooks saw `session` (in the last week).
pub fn knows(dir: &Path, session: &str) -> bool {
    file_of(dir, session).exists()
}

fn file_of(dir: &Path, session: &str) -> PathBuf {
    let name: String = session
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(120)
        .collect();
    let name = if name.is_empty() { "session" } else { &name };
    dir.join(format!("{name}.json"))
}

/// Pictures of sessions untouched for a week.
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > KEEP_FOR);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn fingerprints(checkout: &str) -> BTreeMap<String, String> {
    uncommitted(checkout)
        .into_iter()
        .map(|path| {
            let print = fingerprint(&Path::new(checkout).join(&path));
            (path, print)
        })
        .collect()
}

fn fingerprint(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path) else {
        return "gone".into();
    };
    if meta.is_dir() {
        return "folder".into();
    }
    if meta.len() > MAX_HASHED_BYTES {
        let modified = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|at| at.as_nanos())
            .unwrap_or(0);
        return format!("size:{}:{modified}", meta.len());
    }
    match std::fs::read(path) {
        Ok(bytes) => hex::encode(Sha256::digest(bytes)),
        Err(_) => "unreadable".into(),
    }
}

fn head(checkout: &str) -> Option<String> {
    git(
        checkout,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
    )
    .and_then(|out| out.lines().next().map(str::to_string))
}

fn committed_between(checkout: &str, before: &str, after: &str) -> Vec<String> {
    git(checkout, &["diff", "--name-only", before, after])
        .map(|out| {
            out.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn git(checkout: &str, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(checkout)
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }

    fn repo() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.ts"), "a1\n").unwrap();
        std::fs::write(root.join("b.ts"), "b1\n").unwrap();
        run(&root, &["add", "."]);
        run(&root, &["commit", "-q", "-m", "init"]);
        (dir, root.to_string_lossy().to_string())
    }

    #[test]
    fn what_was_changed_before_the_turn_is_not_the_turns() {
        let (_dir, root) = repo();
        let root_path = Path::new(&root);
        std::fs::write(root_path.join("a.ts"), "a2 by the person\n").unwrap();
        let snapshot = take(&root, "fix b");
        std::fs::write(root_path.join("b.ts"), "b2\n").unwrap();
        std::fs::write(root_path.join("b.test.ts"), "t\n").unwrap();
        let (touched, present) = changes(&snapshot, &root);
        assert_eq!(touched, vec!["b.test.ts".to_string(), "b.ts".to_string()]);
        assert_eq!(present.len(), 3, "{present:?}");
    }

    #[test]
    fn a_file_the_turn_changed_again_or_committed_counts() {
        let (_dir, root) = repo();
        let root_path = Path::new(&root);
        std::fs::write(root_path.join("a.ts"), "a2\n").unwrap();
        std::fs::write(root_path.join("b.ts"), "b2\n").unwrap();
        let snapshot = take(&root, "go on");
        std::fs::write(root_path.join("a.ts"), "a3\n").unwrap();
        run(root_path, &["commit", "-q", "-m", "b", "--", "b.ts"]);
        let (touched, present) = changes(&snapshot, &root);
        assert_eq!(touched, vec!["a.ts".to_string(), "b.ts".to_string()]);
        assert!(present.contains(&"b.ts".to_string()), "{present:?}");
    }

    #[test]
    fn a_turn_that_changed_nothing_touched_nothing() {
        let (_dir, root) = repo();
        std::fs::write(Path::new(&root).join("a.ts"), "a2\n").unwrap();
        let snapshot = take(&root, "what is this?");
        let (touched, present) = changes(&snapshot, &root);
        assert!(touched.is_empty());
        assert_eq!(present, vec!["a.ts".to_string()]);
    }

    #[test]
    fn a_picture_is_kept_per_session() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = TurnSnapshot {
            turn: "t1".into(),
            prompt: "hi".into(),
            checkout: "/x".into(),
            ..Default::default()
        };
        save(dir.path(), "ses/../sion 1", &snapshot).unwrap();
        assert_eq!(load(dir.path(), "ses/../sion 1"), Some(snapshot));
        assert!(dir.path().join("session1.json").exists());
        assert_eq!(load(dir.path(), "other"), None);
    }
}
