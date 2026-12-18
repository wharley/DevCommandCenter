//! The editor's language servers for a task of this machine, run here for a
//! paired desktop whose editor shows it (Zed remote, VS Code Remote): the
//! server reads this machine's files, the desktop only carries the protocol.
//!
//! Each one belongs to the desktop `client` that opened it. What it says goes
//! out as events of that client's subscription to [`STREAM_PATH`]; when the
//! subscription ends (the desktop closed or left), its servers stop, so none
//! is left running here for nobody.
//!
//! While a desktop follows them, this machine's agents get `dcc_diagnostics`
//! too: the question goes to that desktop's editor (whose hub holds the
//! servers' word) as an event, and its answer comes back on
//! `/api/v1/lsp/diagnostics/<ask>`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use dcc_infra::lsp::{child_path, find_server, read_message, Language};
use dcc_remote::frames::{End, Frame, StreamEvent};
use serde_json::{json, Value};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::{mpsc, oneshot};

use crate::diagnostics_tool::{DiagnosticsFuture, DiagnosticsHost};

pub(crate) const STREAM_PATH: &str = "/api/v1/lsp/events/stream";

/// What a server said, for the client that opened it.
#[derive(Clone, Debug)]
pub(crate) struct LspEvent {
    client: String,
    name: &'static str,
    data: Value,
}

struct Process {
    client: String,
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
}

fn processes() -> &'static Mutex<HashMap<String, Arc<Process>>> {
    static PROCESSES: OnceLock<Mutex<HashMap<String, Arc<Process>>>> = OnceLock::new();
    PROCESSES.get_or_init(Default::default)
}

fn events() -> &'static broadcast::Sender<LspEvent> {
    static EVENTS: OnceLock<broadcast::Sender<LspEvent>> = OnceLock::new();
    EVENTS.get_or_init(|| broadcast::channel(4096).0)
}

fn send(client: &str, name: &'static str, data: Value) {
    let _ = events().send(LspEvent {
        client: client.to_string(),
        name,
        data,
    });
}

/// Starts `language`'s server in the checkout at `root` for `client`:
/// `(id, name)`, or `None` when this machine has none.
pub(crate) fn spawn(
    client: &str,
    language: Language,
    root: &str,
) -> Result<Option<(String, String)>, String> {
    let Some(command) = find_server(language, Path::new(root)) else {
        return Ok(None);
    };
    let mut child = Command::new(&command.program)
        .args(&command.args)
        .current_dir(root)
        .env("PATH", child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{}: {error}", command.program.display()))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("the server has no stdin or stdout".into());
    };
    let stderr = child.stderr.take();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = format!("lsp-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let process = Arc::new(Process {
        client: client.to_string(),
        stdin: Mutex::new(stdin),
        child: Mutex::new(child),
    });
    processes()
        .lock()
        .map_err(|_| "lsp registry poisoned".to_string())?
        .insert(id.clone(), process.clone());

    if let Some(stderr) = stderr {
        let (client, id) = (client.to_string(), id.clone());
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                send(&client, "lsp-log", json!({ "id": id, "line": line }));
            }
        });
    }
    let (client, read_id) = (client.to_string(), id.clone());
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        while let Ok(Some(message)) = read_message(&mut reader) {
            send(
                &client,
                "lsp-message",
                json!({ "id": read_id, "message": message }),
            );
        }
        let reason = end(&read_id, "the server exited by itself");
        if let Ok(mut all) = reasons().lock() {
            all.remove(&read_id);
        }
        send(
            &client,
            "lsp-exit",
            json!({ "id": read_id, "reason": reason }),
        );
    });
    Ok(Some((id, command.name)))
}

fn owned(id: &str, client: &str) -> Option<Arc<Process>> {
    processes()
        .lock()
        .ok()?
        .get(id)
        .filter(|process| process.client == client)
        .cloned()
}

/// Bytes the client's connection wrote, as they go on the server's stdin.
pub(crate) fn write(id: &str, client: &str, data: &str) -> Result<(), String> {
    let process = owned(id, client).ok_or("no such language server")?;
    let mut stdin = process.stdin.lock().map_err(|_| "stdin poisoned")?;
    stdin
        .write_all(data.as_bytes())
        .and_then(|()| stdin.flush())
        .map_err(|error| error.to_string())
}

/// Stops one of the client's servers.
pub(crate) fn kill(id: &str, client: &str) -> bool {
    if owned(id, client).is_none() {
        return false;
    }
    end(id, "stopped by the app");
    true
}

/// Why each server that was stopped ended, until its exit is told.
fn reasons() -> &'static Mutex<HashMap<String, &'static str>> {
    static REASONS: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    REASONS.get_or_init(Default::default)
}

/// Stops a server (if it still runs) and says why it ended: the first
/// reason given wins, so its own exit after a stop keeps the stop's.
fn end(id: &str, reason: &'static str) -> &'static str {
    let reason = reasons()
        .lock()
        .map(|mut all| *all.entry(id.to_string()).or_insert(reason))
        .unwrap_or(reason);
    let removed = processes().lock().ok().and_then(|mut all| all.remove(id));
    match removed {
        Some(process) => {
            if let Ok(mut child) = process.child.lock() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        // Gone already: its exit was told; nothing waits for the reason.
        None => {
            if let Ok(mut all) = reasons().lock() {
                all.remove(id);
            }
        }
    }
    reason
}

/// Every server of a client stops (its subscription ended).
fn end_client(client: &str) {
    let ids: Vec<String> = processes()
        .lock()
        .map(|all| {
            all.iter()
                .filter(|(_, process)| process.client == client)
                .map(|(id, _)| id.clone())
                .collect()
        })
        .unwrap_or_default();
    for id in ids {
        end(&id, "the app's stream to this machine ended");
    }
}

/// How many servers a client has here (tests).
#[cfg(test)]
fn running(client: &str) -> usize {
    processes()
        .lock()
        .map(|all| all.values().filter(|p| p.client == client).count())
        .unwrap_or_default()
}

/// The client a subscription path names: `STREAM_PATH?client=<id>`.
pub(crate) fn client_of(path: &str) -> Option<String> {
    let (route, query) = path.split_once('?')?;
    if route != STREAM_PATH {
        return None;
    }
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "client")
        .map(|(_, value)| value.into_owned())
        .filter(|client| !client.is_empty())
}

/// The desktops following this machine's language servers now, the latest
/// last.
fn clients() -> &'static Mutex<Vec<String>> {
    static CLIENTS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    CLIENTS.get_or_init(Default::default)
}

/// Whether a desktop's editor follows this machine now (its agents get
/// `dcc_diagnostics`).
pub(crate) fn has_editor() -> bool {
    clients().lock().is_ok_and(|clients| !clients.is_empty())
}

/// Stops the client's servers when dropped (the subscription ended or was
/// aborted).
struct ClientGuard(String);

impl ClientGuard {
    fn new(client: String) -> Self {
        if let Ok(mut clients) = clients().lock() {
            clients.retain(|other| *other != client);
            clients.push(client.clone());
        }
        Self(client)
    }
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        if let Ok(mut clients) = clients().lock() {
            clients.retain(|other| *other != self.0);
        }
        end_client(&self.0);
        // Its unanswered questions fail now rather than at the timeout.
        if let Ok(mut asks) = asks().lock() {
            asks.retain(|_, (client, _)| *client != self.0);
        }
    }
}

type Ask = (String, oneshot::Sender<Result<String, String>>);

fn asks() -> &'static Mutex<HashMap<u64, Ask>> {
    static ASKS: OnceLock<Mutex<HashMap<u64, Ask>>> = OnceLock::new();
    ASKS.get_or_init(Default::default)
}

/// The editor of the desktop that follows this machine, as the agents'
/// `dcc_diagnostics` sees it.
pub(crate) struct MachineEditor;

impl DiagnosticsHost for MachineEditor {
    fn diagnostics(&self, dir: String, path: Option<String>) -> DiagnosticsFuture {
        let client = clients().lock().ok().and_then(|c| c.last().cloned());
        Box::pin(async move {
            let client = client.ok_or("No DCC editor follows this machine now.")?;
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let ask = NEXT.fetch_add(1, Ordering::Relaxed);
            let (reply, answer) = oneshot::channel();
            asks()
                .lock()
                .map_err(|_| "lsp asks poisoned")?
                .insert(ask, (client.clone(), reply));
            send(
                &client,
                "lsp-diagnostics",
                json!({ "ask": ask, "dir": dir, "path": path }),
            );
            let waited = tokio::time::timeout(ASK_WAIT, answer).await;
            if let Ok(mut asks) = asks().lock() {
                asks.remove(&ask);
            }
            match waited {
                Ok(Ok(answer)) => answer,
                Ok(Err(_)) => Err("The DCC editor left before answering.".into()),
                Err(_) => Err("The DCC editor did not answer in time.".into()),
            }
        })
    }
}

/// Under the tool's own 20 s.
const ASK_WAIT: std::time::Duration = std::time::Duration::from_secs(18);

/// The desktop's answer to one question; false when it is not that client's.
pub(crate) fn answered(ask: u64, client: &str, answer: Result<String, String>) -> bool {
    let waiting = asks().lock().ok().and_then(|mut asks| {
        let owner = asks.get(&ask).map(|(owner, _)| owner.clone())?;
        (owner == client).then(|| asks.remove(&ask)).flatten()
    });
    match waiting {
        Some((_, reply)) => reply.send(answer).is_ok(),
        None => false,
    }
}

/// Sends what the client's servers say until the subscription is cancelled
/// or the channel closes; its servers stop then.
pub(crate) async fn stream(client: String, id: u64, tx: mpsc::Sender<Frame>) {
    let _guard = ClientGuard::new(client.clone());
    let mut events = events().subscribe();
    loop {
        match events.recv().await {
            Ok(event) if event.client == client => {
                let frame = Frame::Evt(StreamEvent {
                    id,
                    event: event.name.to_string(),
                    data: event.data,
                    seq: None,
                });
                if tx.send(frame).await.is_err() {
                    return;
                }
            }
            Ok(_) => {}
            // A message was lost: the desktop's servers start again.
            Err(RecvError::Lagged(_)) => {
                let _ = tx
                    .send(Frame::End(End {
                        id,
                        error: Some("language server output was dropped".into()),
                    }))
                    .await;
                return;
            }
            Err(RecvError::Closed) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clients are this process's: one test follows at a time.
    static ONE_CLIENT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn the_stream_path_names_its_client() {
        assert_eq!(
            client_of("/api/v1/lsp/events/stream?client=mac-1").as_deref(),
            Some("mac-1")
        );
        assert!(client_of("/api/v1/lsp/events/stream").is_none());
        assert!(client_of("/api/v1/lsp/events/stream?client=").is_none());
        assert!(client_of("/api/v1/events/stream?client=mac-1").is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_clients_servers_speak_to_it_alone_and_stop_with_its_stream() {
        // A stand-in server: `cat` echoes each framed message back.
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("node_modules/.bin");
        std::fs::create_dir_all(&bin).unwrap();
        let server = bin.join("vtsls");
        std::fs::write(&server, "#!/bin/sh\nexec cat\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
        let root = dir.path().to_string_lossy().to_string();

        let _one = ONE_CLIENT.lock().await;
        let (tx, mut rx) = mpsc::channel(16);
        let stream = tokio::spawn(stream("mac-a".into(), 7, tx));
        tokio::task::yield_now().await;
        let (id, name) = spawn("mac-a", Language::TypeScript, &root)
            .unwrap()
            .unwrap();
        assert_eq!(name, "vtsls");
        assert_eq!(running("mac-a"), 1);

        // Another client can neither write to it nor stop it.
        assert!(write(&id, "mac-b", "x").is_err());
        assert!(!kill(&id, "mac-b"));

        let body = r#"{"jsonrpc":"2.0","method":"ação"}"#;
        let framed = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        write(&id, "mac-a", &framed).unwrap();
        let Some(Frame::Evt(event)) = rx.recv().await else {
            panic!("an event");
        };
        assert_eq!((event.id, event.event.as_str()), (7, "lsp-message"));
        assert_eq!(event.data["id"], id.as_str());
        assert_eq!(event.data["message"]["method"], "ação");

        // Its exit says who stopped it.
        let (second, _) = spawn("mac-a", Language::TypeScript, &root)
            .unwrap()
            .unwrap();
        assert!(kill(&second, "mac-a"));
        loop {
            let Some(Frame::Evt(event)) = rx.recv().await else {
                panic!("an event");
            };
            if event.event == "lsp-exit" && event.data["id"] == second.as_str() {
                assert_eq!(event.data["reason"], "stopped by the app");
                break;
            }
        }

        // The stream ends: its servers stop.
        stream.abort();
        let _ = stream.await;
        assert_eq!(running("mac-a"), 0);
    }

    #[tokio::test]
    async fn an_agents_question_goes_to_the_following_editor_and_back() {
        let _one = ONE_CLIENT.lock().await;
        let (tx, mut rx) = mpsc::channel(16);
        let stream = tokio::spawn(stream("mac-d".into(), 3, tx));
        while !has_editor() {
            tokio::task::yield_now().await;
        }
        let asked = tokio::spawn(
            MachineEditor.diagnostics("/home/dcc/app".into(), Some("src/a.ts".into())),
        );
        let Some(Frame::Evt(event)) = rx.recv().await else {
            panic!("an event");
        };
        assert_eq!(event.event, "lsp-diagnostics");
        assert_eq!(event.data["dir"], "/home/dcc/app");
        assert_eq!(event.data["path"], "src/a.ts");
        let ask = event.data["ask"].as_u64().unwrap();
        // Another client cannot answer it.
        assert!(!answered(ask, "mac-x", Ok("no".into())));
        assert!(answered(ask, "mac-d", Ok("src/a.ts:1:1 error: x".into())));
        assert_eq!(asked.await.unwrap().unwrap(), "src/a.ts:1:1 error: x");
        stream.abort();
        let _ = stream.await;
    }
}
