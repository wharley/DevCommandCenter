//! The editor's language servers (B6): one per (checkout, language),
//! started when the editor opens the first file of that language there,
//! never when a task is created nor in the background. It stops a while
//! after its last file closes. At most four run (two of the heavy Rust
//! one); past that the oldest with no file open stops. A crash restarts
//! once; the second one waits for "Reiniciar".

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dcc_infra::lsp::{
    Connection, Diagnostic, Encoding, Language, ServerEvent, path_to_uri, uri_to_path,
};
use futures::StreamExt;
use gpui::{App, AppContext, Context, Entity, Global, Task};

use super::task_place::TaskPlace;

/// A bigger file is not sent (the editor's color limit).
pub const MAX_TEXT: usize = 250_000;
const IDLE: Duration = Duration::from_secs(180);
const LIMIT: usize = 4;
const HEAVY_LIMIT: usize = 2;

pub type Key = (String, Language);

/// Starts a server for a language in a checkout: `Ok(None)` when there is
/// none on this machine.
pub type Launcher = Arc<
    dyn Fn(
            Language,
            &Path,
            Box<dyn Fn(ServerEvent) + Send>,
        ) -> Result<Option<(Arc<Connection>, String)>, String>
        + Send
        + Sync,
>;

/// Tests never start a real server unless they install one.
#[cfg(test)]
fn real_launcher() -> Launcher {
    Arc::new(|_, _, _| Ok(None))
}

#[cfg(not(test))]
fn real_launcher() -> Launcher {
    Arc::new(|language, root, on_event| {
        // A task of a machine: its server runs there (F1b).
        if let Some(place) =
            TaskPlace::of(&root.to_string_lossy(), None).filter(|place| !place.is_local())
        {
            return remote::launch(&place, language, on_event);
        }
        let Some(command) = dcc_infra::lsp::find_server(language, root) else {
            return Ok(None);
        };
        let connection = Connection::spawn(&command, root, on_event)
            .map_err(|error| format!("{}: {error}", command.program.display()))?;
        Ok(Some((connection, command.name)))
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerState {
    Starting,
    /// The server's own work (`$/progress`), e.g. indexing.
    Indexing {
        title: String,
        percentage: Option<u32>,
    },
    Ready,
    /// No server for the language on this machine.
    Missing,
    /// Stopped twice: waits for "Reiniciar".
    Crashed,
    /// Four already run with files open.
    Limit,
    /// "Parar" in Settings; opening a file of it again starts it.
    Stopped,
}

struct Doc {
    version: i64,
    text: String,
    /// The text last known to be on disk (opened, saved or re-read).
    base: String,
}

struct Server {
    state: ServerState,
    name: String,
    connection: Option<Arc<Connection>>,
    encoding: Encoding,
    docs: HashMap<String, Doc>,
    diagnostics: HashMap<String, Arc<Vec<Diagnostic>>>,
    /// The hub's `stamp` at each file's latest diagnostics.
    diagnosed: HashMap<String, u64>,
    progress: BTreeMap<String, (String, Option<u32>)>,
    crashes: u8,
    log: String,
    last_used: Instant,
    /// Bumped at each start, so a stopped server's late news is ignored.
    generation: u64,
    _start: Option<Task<()>>,
    _events: Option<Task<()>>,
    _idle: Option<Task<()>>,
}

impl Server {
    fn new() -> Self {
        Self {
            state: ServerState::Starting,
            name: String::new(),
            connection: None,
            encoding: Encoding::default(),
            docs: HashMap::new(),
            diagnostics: HashMap::new(),
            diagnosed: HashMap::new(),
            progress: BTreeMap::new(),
            crashes: 0,
            log: String::new(),
            last_used: Instant::now(),
            generation: 0,
            _start: None,
            _events: None,
            _idle: None,
        }
    }

    fn running(&self) -> bool {
        self.connection.is_some() || self.state == ServerState::Starting
    }

    fn settle_state(&mut self) {
        if self.connection.is_none() {
            return;
        }
        self.state = match self.progress.values().next() {
            Some((title, percentage)) => ServerState::Indexing {
                title: title.clone(),
                percentage: *percentage,
            },
            None => ServerState::Ready,
        };
    }
}

pub struct LspHub {
    servers: HashMap<Key, Server>,
    launcher: Launcher,
    idle_after: Duration,
    /// "Agora não" on a missing server, for the session.
    dismissed: HashSet<Language>,
    /// "Ativar TypeScript/Python" running or failed, on this Mac (`None`)
    /// or a machine.
    installs: HashMap<(Option<String>, Language), admin::Install>,
    installer: admin::Installer,
    /// Counts diagnostics as they come (settling waits on it).
    stamp: u64,
    /// Bumped when an open file is re-read from disk, so its clean tab follows.
    disk_reads: u64,
}

struct HubGlobal(Entity<LspHub>);
impl Global for HubGlobal {}

/// The app's hub, made on first use.
pub fn hub(cx: &mut App) -> Entity<LspHub> {
    if let Some(global) = cx.try_global::<HubGlobal>() {
        return global.0.clone();
    }
    let hub = cx.new(|_| LspHub::new(real_launcher(), IDLE));
    cx.set_global(HubGlobal(hub.clone()));
    hub
}

/// A hub with another launcher (tests).
pub fn install_hub(launcher: Launcher, idle_after: Duration, cx: &mut App) -> Entity<LspHub> {
    let hub = cx.new(|_| LspHub::new(launcher, idle_after));
    cx.set_global(HubGlobal(hub.clone()));
    hub
}

/// The checkout's folder as its server sees it: a machine's own path for a
/// task of a machine, the folder itself here.
fn server_root(root: &str) -> String {
    TaskPlace::of(root, None).map_or_else(|| root.to_string(), |place| place.root)
}

fn uri(root: &str, path: &str) -> String {
    path_to_uri(&Path::new(&server_root(root)).join(path))
}

impl LspHub {
    fn new(launcher: Launcher, idle_after: Duration) -> Self {
        Self {
            servers: HashMap::new(),
            launcher,
            idle_after,
            dismissed: HashSet::new(),
            installs: HashMap::new(),
            installer: admin::real_installer(),
            stamp: 0,
            disk_reads: 0,
        }
    }

    /// A file opens in the editor; its language's server starts if needed.
    pub fn open(&mut self, root: &str, path: &str, text: &str, cx: &mut Context<Self>) {
        let Some(language) = Language::of_path(path) else {
            return;
        };
        if text.len() > MAX_TEXT {
            return;
        }
        let key = (root.to_string(), language);
        let fresh = !self.servers.contains_key(&key);
        let server = self.servers.entry(key.clone()).or_insert_with(Server::new);
        server._idle = None;
        server.last_used = Instant::now();
        server.docs.insert(
            path.to_string(),
            Doc {
                version: 1,
                text: text.to_string(),
                base: text.to_string(),
            },
        );
        if let Some(connection) = &server.connection {
            connection.did_open(&uri(root, path), Language::document_id(path), 1, text);
        }
        // Not found before: maybe installed since.
        if fresh
            || matches!(
                server.state,
                ServerState::Missing | ServerState::Limit | ServerState::Stopped
            )
        {
            self.start(&key, cx);
        }
    }

    /// The text as typed now (the editor waits for a pause).
    pub fn change(&mut self, root: &str, path: &str, text: &str) {
        let Some(server) = Language::of_path(path)
            .and_then(|language| self.servers.get_mut(&(root.to_string(), language)))
        else {
            return;
        };
        let Some(doc) = server.docs.get_mut(path) else {
            return;
        };
        if doc.text == text || text.len() > MAX_TEXT {
            return;
        }
        doc.version += 1;
        doc.text = text.to_string();
        server.last_used = Instant::now();
        if let Some(connection) = &server.connection {
            connection.did_change(&uri(root, path), doc.version, text);
        }
    }

    pub fn saved(&mut self, root: &str, path: &str) {
        let Some(server) = Language::of_path(path)
            .and_then(|language| self.servers.get_mut(&(root.to_string(), language)))
        else {
            return;
        };
        if let Some(doc) = server.docs.get_mut(path) {
            doc.base = doc.text.clone();
        }
        if let Some(connection) = &server.connection {
            connection.did_save(&uri(root, path));
        }
    }

    /// The file's tab closed; with no file of it left, the server stops a
    /// while later.
    pub fn close(&mut self, root: &str, path: &str, cx: &mut Context<Self>) {
        let Some(language) = Language::of_path(path) else {
            return;
        };
        let key = (root.to_string(), language);
        let Some(server) = self.servers.get_mut(&key) else {
            return;
        };
        if server.docs.remove(path).is_none() {
            return;
        }
        if let Some(connection) = &server.connection {
            connection.did_close(&uri(root, path));
        }
        if !server.docs.is_empty() {
            return;
        }
        let after = self.idle_after;
        server._idle = Some(cx.spawn(async move |hub, cx| {
            cx.background_executor().timer(after).await;
            let _ = hub.update(cx, |hub, cx| {
                if hub
                    .servers
                    .get(&key)
                    .is_some_and(|server| server.docs.is_empty())
                {
                    hub.stop(&key, cx);
                }
            });
        }));
    }

    /// "Reiniciar".
    pub fn restart(&mut self, root: &str, language: Language, cx: &mut Context<Self>) {
        let key = (root.to_string(), language);
        let Some(server) = self.servers.get_mut(&key) else {
            return;
        };
        server.crashes = 0;
        if let Some(connection) = server.connection.take() {
            server.generation += 1;
            cx.background_executor()
                .spawn(async move { connection.shutdown() })
                .detach();
        }
        self.start(&key, cx);
    }

    pub fn state(&self, root: &str, language: Language) -> Option<(ServerState, String)> {
        let server = self.servers.get(&(root.to_string(), language))?;
        Some((server.state.clone(), server.name.clone()))
    }

    /// What the server says is wrong in `path`, and how it counts columns.
    pub fn diagnostics(&self, root: &str, path: &str) -> Option<(Arc<Vec<Diagnostic>>, Encoding)> {
        let language = Language::of_path(path)?;
        let server = self.servers.get(&(root.to_string(), language))?;
        Some((server.diagnostics.get(path)?.clone(), server.encoding))
    }

    /// The server's last output (what "Ver log" shows).
    pub fn log(&self, root: &str, language: Language) -> String {
        let Some(server) = self.servers.get(&(root.to_string(), language)) else {
            return String::new();
        };
        match &server.connection {
            Some(connection) => connection.log(),
            None => server.log.clone(),
        }
    }

    pub fn dismiss(&mut self, language: Language, cx: &mut Context<Self>) {
        self.dismissed.insert(language);
        cx.notify();
    }

    pub fn is_dismissed(&self, language: Language) -> bool {
        self.dismissed.contains(&language)
    }

    /// How many servers run (tests and Settings).
    pub fn running(&self) -> usize {
        self.servers.values().filter(|s| s.running()).count()
    }

    fn stop(&mut self, key: &Key, cx: &mut Context<Self>) {
        if let Some(server) = self.servers.remove(key) {
            if let Some(connection) = server.connection {
                cx.background_executor()
                    .spawn(async move { connection.shutdown() })
                    .detach();
            }
            cx.notify();
        }
    }

    /// Room for one more, stopping the oldest idle one if it takes that.
    fn make_room(&mut self, key: &Key, cx: &mut Context<Self>) -> bool {
        loop {
            let others = || {
                self.servers
                    .iter()
                    .filter(|(other, server)| *other != key && server.running())
            };
            let total = others().count();
            let heavy = others().filter(|(other, _)| other.1.heavy()).count();
            let full = total >= LIMIT || (key.1.heavy() && heavy >= HEAVY_LIMIT);
            if !full {
                return true;
            }
            let oldest = others()
                .filter(|(other, server)| {
                    server.docs.is_empty() && (total >= LIMIT || other.1.heavy())
                })
                .min_by_key(|(_, server)| server.last_used)
                .map(|(other, _)| other.clone());
            match oldest {
                Some(oldest) => self.stop(&oldest, cx),
                None => return false,
            }
        }
    }

    fn start(&mut self, key: &Key, cx: &mut Context<Self>) {
        if !self.make_room(key, cx) {
            if let Some(server) = self.servers.get_mut(key) {
                server.state = ServerState::Limit;
            }
            cx.notify();
            return;
        }
        let Some(server) = self.servers.get_mut(key) else {
            return;
        };
        server.generation += 1;
        server.state = ServerState::Starting;
        server.progress.clear();
        let generation = server.generation;
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let events_key = key.clone();
        server._events = Some(cx.spawn(async move |hub, cx| {
            while let Some(event) = rx.next().await {
                let alive = hub.update(cx, |hub, cx| {
                    hub.on_event(&events_key, generation, event, cx)
                });
                if alive.is_err() {
                    return;
                }
            }
        }));
        let launcher = self.launcher.clone();
        let (root, language) = (PathBuf::from(&key.0), key.1);
        let server_root = PathBuf::from(server_root(&key.0));
        let start_key = key.clone();
        server._start = Some(cx.spawn(async move |hub, cx| {
            let launched = cx
                .background_executor()
                .spawn(async move {
                    let on_event = Box::new(move |event| {
                        let _ = tx.unbounded_send(event);
                    });
                    let Some((connection, name)) = launcher(language, &root, on_event)? else {
                        return Ok(None);
                    };
                    match connection.initialize(&server_root) {
                        Ok(encoding) => Ok(Some((connection, name, encoding))),
                        Err(error) => {
                            let log = connection.log();
                            connection.shutdown();
                            Err(format!("{name}: {error}\n{log}"))
                        }
                    }
                })
                .await;
            let _ = hub.update(cx, |hub, cx| {
                hub.started(&start_key, generation, launched, cx)
            });
        }));
        cx.notify();
    }

    fn started(
        &mut self,
        key: &Key,
        generation: u64,
        launched: Result<Option<(Arc<Connection>, String, Encoding)>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self
            .servers
            .get_mut(key)
            .filter(|server| server.generation == generation)
        else {
            // Stopped while starting.
            if let Ok(Some((connection, ..))) = launched {
                cx.background_executor()
                    .spawn(async move { connection.shutdown() })
                    .detach();
            }
            return;
        };
        match launched {
            Ok(None) => server.state = ServerState::Missing,
            Ok(Some((connection, name, encoding))) => {
                for (path, doc) in &server.docs {
                    connection.did_open(
                        &uri(&key.0, path),
                        Language::document_id(path),
                        doc.version,
                        &doc.text,
                    );
                }
                server.name = name;
                server.encoding = encoding;
                server.connection = Some(connection);
                server.settle_state();
            }
            Err(error) => {
                server.log = error;
                self.crashed(key, cx);
                return;
            }
        }
        cx.notify();
    }

    fn crashed(&mut self, key: &Key, cx: &mut Context<Self>) {
        let Some(server) = self.servers.get_mut(key) else {
            return;
        };
        if let Some(connection) = server.connection.take() {
            server.log = connection.log();
        }
        server.generation += 1;
        server.diagnostics.clear();
        server.progress.clear();
        server.crashes += 1;
        if server.crashes < 2 {
            self.start(key, cx);
        } else {
            server.state = ServerState::Crashed;
            cx.notify();
        }
    }

    fn on_event(&mut self, key: &Key, generation: u64, event: ServerEvent, cx: &mut Context<Self>) {
        let Some(server) = self
            .servers
            .get_mut(key)
            .filter(|server| server.generation == generation)
        else {
            return;
        };
        match event {
            ServerEvent::Diagnostics { uri, items, .. } => {
                let Some(path) = relative(&key.0, &uri) else {
                    return;
                };
                self.stamp += 1;
                server.diagnosed.insert(path.clone(), self.stamp);
                server.diagnostics.insert(path, Arc::new(items));
            }
            ServerEvent::Progress {
                token,
                title,
                message,
                percentage,
                done,
            } => {
                if done {
                    server.progress.remove(&token);
                } else {
                    let entry = server.progress.entry(token).or_default();
                    if let Some(title) = title.or(message)
                        && entry.0.is_empty()
                    {
                        entry.0 = title;
                    }
                    if percentage.is_some() {
                        entry.1 = percentage;
                    }
                }
                server.settle_state();
            }
            ServerEvent::Exited => {
                // While starting, the failed handshake reports it (with the log).
                if server.connection.is_some() {
                    self.crashed(key, cx);
                }
                return;
            }
        }
        cx.notify();
    }
}

/// The checkout's path of a file the server names (servers may resolve
/// symlinks, e.g. `/tmp` → `/private/tmp`).
fn relative(root: &str, uri: &str) -> Option<String> {
    let path = uri_to_path(uri)?;
    let root = server_root(root);
    let root = Path::new(&root);
    let inside = path
        .strip_prefix(root)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let canonical = root.canonicalize().ok()?;
            path.strip_prefix(canonical).ok().map(Path::to_path_buf)
        })?;
    Some(inside.to_string_lossy().replace('\\', "/"))
}

#[path = "lsp_admin.rs"]
mod admin;
#[path = "lsp_disk.rs"]
mod disk;
pub use admin::{Install, Installer, ServerInfo};
pub use disk::fresh_problems;
#[path = "lsp_mcp.rs"]
pub mod mcp;
#[path = "lsp_query.rs"]
mod query;
#[path = "lsp_remote.rs"]
mod remote;
#[path = "lsp_turns.rs"]
pub mod turns;
pub use query::{Asking, Problem, path_in};

#[cfg(test)]
#[path = "lsp_tests.rs"]
mod tests;
