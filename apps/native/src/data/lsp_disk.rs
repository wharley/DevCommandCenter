//! The editor's servers read without a screen (B6, slice 6): an agent
//! changes files on disk, so the open files with no unsaved edit are re-read
//! (their clean tabs follow), and the caller waits for the servers' errors
//! to settle before reading them (the turn's recap, `dcc_diagnostics`).
//! Nothing here starts a server: only the editor does.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use gpui::{AsyncApp, Context, WeakEntity};

use super::{LspHub, MAX_TEXT, Problem, ServerState, TaskPlace, uri};

/// No new word from the servers for this long: settled.
const QUIET: Duration = Duration::from_millis(400);
/// Never waits longer (a server that does not answer a change).
const MOST: Duration = Duration::from_secs(5);
const STEP: Duration = Duration::from_millis(100);

fn inside(path: &str, root: &str) -> bool {
    path.strip_prefix(root)
        .is_some_and(|rest| rest.starts_with('/'))
}

impl LspHub {
    /// The checkouts with a running server at `dir`, inside it or around
    /// it (a task's folder may be a subfolder of the editor's checkout).
    pub fn roots_at(&self, dir: &str) -> Vec<String> {
        let dir = dir.trim_end_matches('/');
        let mut roots: Vec<String> = self
            .servers
            .iter()
            .filter(|(_, server)| server.connection.is_some())
            .map(|((root, _), _)| root.clone())
            .filter(|root| {
                let root = root.trim_end_matches('/');
                root == dir || inside(dir, root) || inside(root, dir)
            })
            .collect();
        roots.sort();
        roots.dedup();
        roots
    }

    /// The checkout's open files with no unsaved edit (what a re-read may
    /// change).
    fn clean_open(&self, root: &str) -> Vec<String> {
        let mut paths: Vec<String> = self
            .servers
            .iter()
            .filter(|((at, _), _)| at == root)
            .flat_map(|(_, server)| {
                server
                    .docs
                    .iter()
                    .filter(|(_, doc)| doc.text == doc.base)
                    .map(|(path, _)| path.clone())
            })
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// The re-read texts of the checkout's clean open files; the ones that
    /// changed go to their server. Returns those.
    fn apply_disk(
        &mut self,
        root: &str,
        texts: &HashMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Vec<String> {
        let mut changed = Vec::new();
        for ((at, _), server) in self.servers.iter_mut().filter(|((at, _), _)| at == root) {
            for (path, doc) in server.docs.iter_mut() {
                if doc.text != doc.base {
                    continue;
                }
                let Some(disk) = texts.get(path) else {
                    continue;
                };
                if *disk == doc.text || disk.len() > MAX_TEXT {
                    continue;
                }
                doc.version += 1;
                doc.text = disk.clone();
                doc.base = disk.clone();
                if let Some(connection) = &server.connection {
                    connection.did_change(&uri(at, path), doc.version, &doc.text);
                }
                changed.push(path.clone());
            }
        }
        if !changed.is_empty() {
            self.disk_reads += 1;
            cx.notify();
        }
        changed
    }

    /// Bumped at each re-read that changed a file.
    pub fn disk_reads(&self) -> u64 {
        self.disk_reads
    }

    /// `path` as last read from disk, while the hub has no unsaved text of
    /// it (what its clean tab shows).
    pub fn disk_text(&self, root: &str, path: &str) -> Option<&str> {
        self.servers
            .iter()
            .filter(|((at, _), _)| at == root)
            .find_map(|(_, server)| server.docs.get(path))
            .filter(|doc| doc.text == doc.base)
            .map(|doc| doc.base.as_str())
    }

    /// A server of the checkout still starts or indexes, or has not
    /// answered a re-read file since `since`.
    fn unsettled(&self, root: &str, since: u64, changed: &[String]) -> bool {
        self.servers
            .iter()
            .filter(|((at, _), _)| at == root)
            .any(|(_, server)| {
                matches!(
                    server.state,
                    ServerState::Starting | ServerState::Indexing { .. }
                ) || (server.connection.is_some()
                    && changed.iter().any(|path| {
                        server.docs.contains_key(path)
                            && server
                                .diagnosed
                                .get(path)
                                .is_none_or(|stamp| *stamp <= since)
                    }))
            })
    }
}

/// Waits until the checkout's servers answered the re-read files and went
/// quiet, a few seconds at most.
async fn settle(
    hub: &WeakEntity<LspHub>,
    root: &str,
    since: u64,
    changed: &[String],
    cx: &mut AsyncApp,
) {
    let clock = cx.background_executor().clone();
    let start = clock.now();
    let mut last = (since, start);
    loop {
        cx.background_executor().timer(STEP).await;
        let Ok((stamp, busy)) = hub.update(cx, |hub, _| {
            (hub.stamp, hub.unsettled(root, since, changed))
        }) else {
            return;
        };
        let now = clock.now();
        if stamp != last.0 {
            last = (stamp, now);
        }
        if (!busy && now - last.1 >= QUIET) || now - start >= MOST {
            return;
        }
    }
}

/// The files as they are where the checkout lives: this Mac's disk, or the
/// task's machine (F1b).
fn read_disk(root: &str, paths: &[String]) -> HashMap<String, String> {
    if let Some(place) = TaskPlace::of(root, None).filter(|place| !place.is_local()) {
        return super::remote::read_files(&place, paths);
    }
    paths
        .iter()
        .filter_map(|path| {
            let text = std::fs::read_to_string(Path::new(root).join(path)).ok()?;
            Some((path.clone(), text))
        })
        .collect()
}

/// The checkout's problems as the disk is now: clean open files re-read,
/// then the servers' settled word. `None` once the hub is gone.
pub async fn fresh_problems(
    hub: WeakEntity<LspHub>,
    root: String,
    cx: &mut AsyncApp,
) -> Option<Vec<Problem>> {
    let paths = hub.update(cx, |hub, _| hub.clean_open(&root)).ok()?;
    let at = root.clone();
    let texts = cx
        .background_executor()
        .spawn(async move { read_disk(&at, &paths) })
        .await;
    let (since, changed) = hub
        .update(cx, |hub, cx| (hub.stamp, hub.apply_disk(&root, &texts, cx)))
        .ok()?;
    settle(&hub, &root, since, &changed, cx).await;
    hub.update(cx, |hub, _| hub.problems(&root)).ok()
}

impl LspHub {
    /// The checkout's running servers by name, and how many files the
    /// editor has open in them.
    pub fn checked(&self, root: &str) -> (Vec<String>, usize) {
        let mut names = Vec::new();
        let mut files = 0;
        for ((at, _), server) in &self.servers {
            if at == root && server.connection.is_some() {
                names.push(server.name.clone());
                files += server.docs.len();
            }
        }
        names.sort();
        (names, files)
    }
}
