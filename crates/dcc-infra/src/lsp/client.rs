//! A running language server: requests with their answers, notifications
//! both ways, and the server's own requests answered at once so it never
//! waits on us. One thread reads the server; writes take a lock.

use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::diagnostic::Diagnostic;
use super::position::{path_to_uri, Encoding};
use super::servers::ServerCommand;
use super::transport::{read_message, write_message};

/// What the server tells us without being asked.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerEvent {
    Diagnostics {
        uri: String,
        version: Option<i64>,
        items: Vec<Diagnostic>,
    },
    /// `$/progress` of a piece of work (indexing): begin, report, end.
    Progress {
        token: String,
        title: Option<String>,
        message: Option<String>,
        percentage: Option<u32>,
        done: bool,
    },
    /// The server's output ended: it quit or crashed.
    Exited,
}

type Answer = Result<Value, String>;
const LOG_LINES: usize = 200;

pub struct Connection {
    writer: Mutex<Box<dyn Write + Send>>,
    pending: Mutex<HashMap<i64, mpsc::Sender<Answer>>>,
    next_id: AtomicI64,
    /// The server's output ended: nothing more will be answered.
    closed: AtomicBool,
    log: Mutex<VecDeque<String>>,
    child: Mutex<Option<Child>>,
}

impl Connection {
    /// Starts the server in `root` and listens to it.
    pub fn spawn(
        command: &ServerCommand,
        root: &Path,
        on_event: impl Fn(ServerEvent) + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        let mut child = Command::new(&command.program)
            .args(&command.args)
            .current_dir(root)
            .env("PATH", super::install::child_path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no stdout"))?;
        let stderr = child.stderr.take();
        let connection = Self::new(Box::new(stdin), Some(child));
        if let Some(stderr) = stderr {
            let weak = Arc::downgrade(&connection);
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    match weak.upgrade() {
                        Some(connection) => connection.push_log(line),
                        None => return,
                    }
                }
            });
        }
        connection.listen(stdout, on_event);
        Ok(connection)
    }

    /// A server on any pair of streams (tests run one in a thread).
    pub fn from_streams(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        on_event: impl Fn(ServerEvent) + Send + 'static,
    ) -> Arc<Self> {
        let connection = Self::new(Box::new(writer), None);
        connection.listen(reader, on_event);
        connection
    }

    fn new(writer: Box<dyn Write + Send>, child: Option<Child>) -> Arc<Self> {
        Arc::new(Self {
            writer: Mutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            closed: AtomicBool::new(false),
            log: Mutex::new(VecDeque::new()),
            child: Mutex::new(child),
        })
    }

    fn listen(
        self: &Arc<Self>,
        reader: impl Read + Send + 'static,
        on_event: impl Fn(ServerEvent) + Send + 'static,
    ) {
        let connection = self.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(reader);
            loop {
                match read_message(&mut reader) {
                    Ok(Some(message)) => connection.handle(message, &on_event),
                    Ok(None) => break,
                    Err(error) => {
                        connection.push_log(format!("[dcc] {error}"));
                        break;
                    }
                }
            }
            connection.closed.store(true, Ordering::SeqCst);
            for (_, waiting) in connection.pending.lock().unwrap().drain() {
                let _ = waiting.send(Err("server exited".into()));
            }
            on_event(ServerEvent::Exited);
        });
    }

    fn handle(&self, message: Value, on_event: &impl Fn(ServerEvent)) {
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned();
        match (method, id) {
            (Some(method), Some(id)) => self.answer_server(method, id, &message),
            (None, Some(id)) => {
                let Some(id) = id.as_i64() else { return };
                let waiting = self.pending.lock().unwrap().remove(&id);
                if let Some(waiting) = waiting {
                    let answer = match message.get("error") {
                        Some(error) => Err(error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("request failed")
                            .to_string()),
                        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    let _ = waiting.send(answer);
                }
            }
            (Some(method), None) => {
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                if let Some(event) = self.notification(method, &params) {
                    on_event(event);
                }
            }
            (None, None) => {}
        }
    }

    /// The server asks: the plain answer each needs.
    fn answer_server(&self, method: &str, id: Value, message: &Value) {
        let reply = match method {
            "workspace/configuration" => {
                let items = message
                    .pointer("/params/items")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                json!({"jsonrpc": "2.0", "id": id, "result": vec![Value::Null; items]})
            }
            "window/workDoneProgress/create"
            | "client/registerCapability"
            | "client/unregisterCapability"
            | "workspace/workspaceFolders"
            | "window/showMessageRequest" => {
                json!({"jsonrpc": "2.0", "id": id, "result": Value::Null})
            }
            _ => json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("{method} is not supported")}}),
        };
        self.send(&reply);
    }

    fn notification(&self, method: &str, params: &Value) -> Option<ServerEvent> {
        match method {
            "textDocument/publishDiagnostics" => Some(ServerEvent::Diagnostics {
                uri: params.get("uri")?.as_str()?.to_string(),
                version: params.get("version").and_then(Value::as_i64),
                items: params
                    .get("diagnostics")?
                    .as_array()?
                    .iter()
                    .filter_map(Diagnostic::from_value)
                    .collect(),
            }),
            "$/progress" => {
                let token = match params.get("token")? {
                    Value::String(token) => token.clone(),
                    other => other.to_string(),
                };
                let value = params.get("value")?;
                let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
                Some(ServerEvent::Progress {
                    token,
                    title: text("title"),
                    message: text("message"),
                    percentage: value
                        .get("percentage")
                        .and_then(Value::as_u64)
                        .map(|p| p.min(100) as u32),
                    done: value.get("kind").and_then(Value::as_str) == Some("end"),
                })
            }
            "window/logMessage" | "window/showMessage" => {
                if let Some(text) = params.get("message").and_then(Value::as_str) {
                    self.push_log(text.to_string());
                }
                None
            }
            _ => None,
        }
    }

    /// A line for "Ver log" (a server elsewhere sends its own here).
    pub fn push_log(&self, line: String) {
        let mut log = self.log.lock().unwrap();
        log.push_back(line);
        while log.len() > LOG_LINES {
            log.pop_front();
        }
    }

    /// The server's last lines of output, for "Ver log".
    pub fn log(&self) -> String {
        self.log
            .lock()
            .unwrap()
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn send(&self, message: &Value) -> bool {
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, message).is_ok()
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Asks; the answer arrives on the returned channel.
    pub fn request(&self, method: &str, params: Value) -> (i64, mpsc::Receiver<Answer>) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, tx.clone());
        let sent =
            self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        // A server that already quit answers nothing: fail now, not at the timeout.
        if !sent || self.closed.load(Ordering::SeqCst) {
            self.pending.lock().unwrap().remove(&id);
            let _ = tx.send(Err("server is not running".into()));
        }
        (id, rx)
    }

    /// Asks and waits; past `timeout` the request is cancelled.
    pub fn request_blocking(&self, method: &str, params: Value, timeout: Duration) -> Answer {
        let (id, rx) = self.request(method, params);
        match rx.recv_timeout(timeout) {
            Ok(answer) => answer,
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                self.notify("$/cancelRequest", json!({"id": id}));
                Err(format!("{method} took too long"))
            }
        }
    }

    /// The handshake; returns how the server counts columns.
    pub fn initialize(&self, root: &Path) -> Result<Encoding, String> {
        let uri = path_to_uri(root);
        let name = root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // Servers quit when this process dies: only one started here can
        // watch it (one on another machine would see no such process).
        let process_id = self.child.lock().unwrap().is_some().then(std::process::id);
        let params = json!({
            "processId": process_id,
            "clientInfo": {"name": "Dev Command Center"},
            "rootUri": uri,
            "rootPath": root.to_string_lossy(),
            "workspaceFolders": [{"uri": uri, "name": name}],
            "capabilities": {
                "general": {"positionEncodings": ["utf-8", "utf-16"]},
                "window": {"workDoneProgress": true},
                "workspace": {"configuration": true, "workspaceFolders": true},
                "textDocument": {
                    "synchronization": {"didSave": true, "dynamicRegistration": false},
                    "publishDiagnostics": {"versionSupport": true, "relatedInformation": false},
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "definition": {"linkSupport": true},
                    "references": {"dynamicRegistration": false},
                    "completion": {
                        "contextSupport": true,
                        "completionItem": {
                            "snippetSupport": false,
                            "documentationFormat": ["markdown", "plaintext"],
                            "labelDetailsSupport": true,
                            "insertReplaceSupport": true,
                            "preselectSupport": true,
                            "resolveSupport": {"properties": ["documentation", "detail", "additionalTextEdits"]}
                        },
                        "completionList": {"itemDefaults": ["editRange", "insertTextFormat", "data"]}
                    }
                }
            }
        });
        let result = self.request_blocking("initialize", params, Duration::from_secs(60))?;
        let encoding = Encoding::from_name(
            result
                .pointer("/capabilities/positionEncoding")
                .and_then(Value::as_str),
        );
        self.notify("initialized", json!({}));
        Ok(encoding)
    }

    pub fn did_open(&self, uri: &str, language_id: &str, version: i64, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": language_id, "version": version, "text": text}}),
        );
    }

    /// The whole text again (simpler than ranges, fine up to the editor's limit).
    pub fn did_change(&self, uri: &str, version: i64, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]}),
        );
    }

    pub fn did_save(&self, uri: &str) {
        self.notify(
            "textDocument/didSave",
            json!({"textDocument": {"uri": uri}}),
        );
    }

    pub fn did_close(&self, uri: &str) {
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }

    /// Asks the server to quit, then makes sure it did. Blocks up to ~4s.
    pub fn shutdown(&self) {
        let _ = self.request_blocking("shutdown", Value::Null, Duration::from_secs(2));
        self.notify("exit", Value::Null);
        let Some(mut child) = self.child.lock().unwrap().take() else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    /// The process's id while it runs (its memory, in Settings).
    pub fn pid(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().map(Child::id)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.get_mut().ok().and_then(Option::take) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handshake_documents_and_shutdown_go_through() {
        let (tx, rx) = mpsc::channel();
        let (connection, seen) = super::super::fake::connect(move |e| {
            let _ = tx.send(e);
        });
        let encoding = connection.initialize(Path::new("/tmp/project")).unwrap();
        assert_eq!(encoding, Encoding::Utf8);
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut progress = Vec::new();
        for _ in 0..3 {
            if let ServerEvent::Progress {
                percentage, done, ..
            } = next()
            {
                progress.push((percentage, done));
            }
        }
        assert_eq!(
            progress,
            vec![(Some(0), false), (Some(45), false), (Some(100), true)]
        );
        connection.did_open("file:///tmp/project/a.rs", "rust", 1, "let x = 1;\nok\n");
        match next() {
            ServerEvent::Diagnostics {
                uri,
                version,
                items,
            } => {
                assert_eq!(uri, "file:///tmp/project/a.rs");
                assert_eq!(version, Some(1));
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].range.start.character, 4);
            }
            other => panic!("expected diagnostics, got {other:?}"),
        }
        connection.did_change("file:///tmp/project/a.rs", 2, "fine\n");
        assert!(matches!(next(), ServerEvent::Diagnostics { items, .. } if items.is_empty()));
        connection.shutdown();
        assert_eq!(next(), ServerEvent::Exited);
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![
                "initialize",
                "",
                "initialized",
                "textDocument/didOpen",
                "textDocument/didChange",
                "shutdown",
                "exit"
            ],
            "the empty method is our answer to workspace/configuration"
        );
    }
}
