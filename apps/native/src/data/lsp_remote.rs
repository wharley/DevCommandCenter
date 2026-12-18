//! A language server on the machine that owns the task (F1b), as Zed's
//! remote and VS Code Remote run theirs where the code is. The hub keeps
//! talking to a [`Connection`]; only its two ends cross: what this app writes
//! goes to the server's stdin through `/api/v1/lsp/<id>/write`, in order and
//! off the main thread, and what the server says comes on the machine's
//! `/api/v1/lsp/events/stream` for this app's client.
//!
//! The stream is one per machine. When it ends (the machine left, this app
//! closed), the machine stops this client's servers and each connection here
//! sees its end: the hub starts it again, as after a crash.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread;
use std::time::Duration;

use dcc_infra::lsp::{Connection, Language, ServerEvent, write_message};
use serde_json::{Value, json};

use crate::data::desktop_api::{DesktopApi, LSP_STREAM, encode};
use crate::data::sse::{Body, SseFrames};
use crate::data::task_place::TaskPlace;

/// The machine's keep-alive is every 15 s.
const READ_TIMEOUT: Duration = Duration::from_secs(45);

/// This app's name on the machines, for this run.
fn client() -> &'static str {
    static CLIENT: OnceLock<String> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_nanos())
            .unwrap_or_default();
        format!("mac-{}-{nanos:x}", std::process::id())
    })
}

/// One running server's end here.
struct Route {
    /// The framed messages for the connection's reader.
    to_reader: Sender<Vec<u8>>,
    /// Its "Ver log".
    connection: Weak<Connection>,
}

#[derive(Default)]
struct Machine {
    streaming: bool,
    routes: HashMap<String, Route>,
}

fn machines() -> &'static Mutex<HashMap<String, Machine>> {
    static MACHINES: OnceLock<Mutex<HashMap<String, Machine>>> = OnceLock::new();
    MACHINES.get_or_init(Default::default)
}

/// Starts `language`'s server in the task's folder on its machine: the
/// connection and the server's name, or `None` when the machine has none.
pub(super) fn launch(
    place: &TaskPlace,
    language: Language,
    on_event: Box<dyn Fn(ServerEvent) + Send>,
) -> Result<Option<(Arc<Connection>, String)>, String> {
    let machine = place.machine.clone().ok_or("not a machine's task")?;
    let api = place
        .machine_api()
        .ok_or("this computer's DCC is not running")?;
    follow(&machine, &api)?;
    let answer = api
        .post(
            "/api/v1/lsp/spawn",
            &json!({
                "workspaceRoot": place.root,
                "language": language.key(),
                "client": client(),
            }),
        )
        .map_err(|error| error.to_string())?;
    if answer.get("missing").and_then(Value::as_bool) == Some(true) {
        return Ok(None);
    }
    let text = |key: &str| answer.get(key).and_then(Value::as_str).map(str::to_string);
    let (Some(id), Some(name)) = (text("id"), text("name")) else {
        return Err("the machine did not start the server".into());
    };
    let (to_reader, from_machine) = mpsc::channel();
    let writer = RemoteWriter::start(api, machine.clone(), id.clone());
    let connection = Connection::from_streams(
        ChannelReader {
            from_machine,
            pending: Vec::new(),
            at: 0,
        },
        writer,
        on_event,
    );
    if let Ok(mut all) = machines().lock() {
        all.entry(machine).or_default().routes.insert(
            id,
            Route {
                to_reader,
                connection: Arc::downgrade(&connection),
            },
        );
    }
    Ok(Some((connection, name)))
}

/// Opens the machine's stream for this client once; it is open on return,
/// so nothing the new server says is missed.
fn follow(machine: &str, api: &DesktopApi) -> Result<(), String> {
    {
        let mut all = machines().lock().map_err(|_| "lsp routes poisoned")?;
        let entry = all.entry(machine.to_string()).or_default();
        if entry.streaming {
            return Ok(());
        }
        entry.streaming = true;
    }
    let path = format!("{LSP_STREAM}?client={}", encode(client()));
    let opened = api.open_stream(&path, READ_TIMEOUT);
    let (reader, chunked) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            ended(machine, &error.to_string());
            return Err(error.to_string());
        }
    };
    let machine = machine.to_string();
    thread::spawn(move || {
        let mut body = Body::new(reader, chunked);
        let mut frames = SseFrames::default();
        let mut buffer = [0u8; 32 * 1024];
        let why = loop {
            while let Some((name, data)) = frames.next_frame() {
                deliver(&machine, &name, &data);
            }
            match body.read(&mut buffer) {
                Ok(0) => break "closed".to_string(),
                Err(error) => break error.to_string(),
                Ok(read) => frames.feed(&buffer[..read]),
            }
        };
        ended(&machine, &why);
    });
    Ok(())
}

/// The stream ended: every server of the machine here sees its end, and
/// its "Ver log" says so.
fn ended(machine: &str, why: &str) {
    let gone = machines()
        .lock()
        .ok()
        .and_then(|mut all| all.remove(machine));
    for route in gone
        .into_iter()
        .flat_map(|machine| machine.routes.into_values())
    {
        if let Some(connection) = route.connection.upgrade() {
            connection.push_log(format!("[dcc] the machine's stream ended: {why}"));
        }
    }
}

/// A line in one server's "Ver log".
fn log_to(machine: &str, id: &str, line: String) {
    let connection = machines()
        .lock()
        .ok()
        .and_then(|all| all.get(machine)?.routes.get(id)?.connection.upgrade());
    if let Some(connection) = connection {
        connection.push_log(line);
    }
}

/// One event of the stream, to its server's end here.
fn deliver(machine: &str, name: &str, data: &str) {
    let value: Value = serde_json::from_str(data).unwrap_or(Value::Null);
    if name == "lsp-diagnostics" {
        answer_agent(machine, &value);
        return;
    }
    let Some(id) = value.get("id").and_then(Value::as_str) else {
        return;
    };
    let Ok(mut all) = machines().lock() else {
        return;
    };
    let Some(routes) = all.get_mut(machine).map(|machine| &mut machine.routes) else {
        return;
    };
    match name {
        "lsp-message" => {
            let Some(route) = routes.get(id) else {
                return;
            };
            let mut framed = Vec::new();
            if write_message(&mut framed, &value["message"]).is_ok() {
                let _ = route.to_reader.send(framed);
            }
        }
        "lsp-log" => {
            let line = value["line"].as_str().unwrap_or_default().to_string();
            if let Some(connection) = routes.get(id).and_then(|route| route.connection.upgrade()) {
                connection.push_log(line);
            }
        }
        // Dropping the route ends the connection's reader.
        "lsp-exit" => {
            if let Some(route) = routes.remove(id) {
                let reason = value["reason"].as_str().unwrap_or("it exited");
                if let Some(connection) = route.connection.upgrade() {
                    connection.push_log(format!("[dcc] on the machine: {reason}"));
                }
            }
        }
        _ => {}
    }
}

/// A machine's agent asked `dcc_diagnostics`: this editor answers for the
/// checkout there, off the stream's thread.
fn answer_agent(machine: &str, question: &Value) {
    let (Some(ask), Some(dir)) = (question["ask"].as_u64(), question["dir"].as_str()) else {
        return;
    };
    let place = TaskPlace {
        machine: Some(machine.to_string()),
        root: dir.to_string(),
        task: None,
    };
    let path = question["path"].as_str().map(str::to_string);
    thread::spawn(move || {
        let Some(api) = place.machine_api() else {
            return;
        };
        let answer = super::mcp::ask_blocking(place.path_here(), path);
        let body = match answer {
            Ok(report) => json!({ "client": client(), "report": report }),
            Err(error) => json!({ "client": client(), "error": error }),
        };
        let _ = api.post(&format!("/api/v1/lsp/diagnostics/{ask}"), &body);
    });
}

/// The connection's reader: the framed messages the stream delivers; the
/// end once its route is gone.
struct ChannelReader {
    from_machine: Receiver<Vec<u8>>,
    pending: Vec<u8>,
    at: usize,
}

impl Read for ChannelReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.pending.len() {
            match self.from_machine.recv() {
                Ok(next) => {
                    self.pending = next;
                    self.at = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let count = buf.len().min(self.pending.len() - self.at);
        buf[..count].copy_from_slice(&self.pending[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

enum Outgoing {
    Data(Vec<u8>),
    Stop,
}

/// The connection's writer: each flush goes to the machine in order, on a
/// thread of its own, so typing never waits for the network. Dropped, it
/// stops the server there.
struct RemoteWriter {
    pending: Vec<u8>,
    to_machine: Sender<Outgoing>,
}

impl RemoteWriter {
    fn start(api: DesktopApi, machine: String, id: String) -> Self {
        let (to_machine, outgoing) = mpsc::channel::<Outgoing>();
        thread::spawn(move || {
            let write = format!("/api/v1/lsp/{}/write", encode(&id));
            for message in outgoing {
                match message {
                    Outgoing::Data(bytes) => {
                        let data = String::from_utf8_lossy(&bytes);
                        let sent = api.post(&write, &json!({ "client": client(), "data": data }));
                        if let Err(error) = sent {
                            log_to(
                                &machine,
                                &id,
                                format!("[dcc] writing to it failed: {error}"),
                            );
                            break;
                        }
                    }
                    Outgoing::Stop => break,
                }
            }
            let kill = format!("/api/v1/lsp/{}/kill", encode(&id));
            let _ = api.post(&kill, &json!({ "client": client() }));
        });
        Self {
            pending: Vec::new(),
            to_machine,
        }
    }
}

impl Write for RemoteWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let bytes = std::mem::take(&mut self.pending);
        self.to_machine
            .send(Outgoing::Data(bytes))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))
    }
}

impl Drop for RemoteWriter {
    fn drop(&mut self) {
        let _ = self.to_machine.send(Outgoing::Stop);
    }
}

/// The task's files as they are on its machine (the turn's re-read).
pub(super) fn read_files(place: &TaskPlace, paths: &[String]) -> HashMap<String, String> {
    let Some(api) = place.machine_api() else {
        return HashMap::new();
    };
    api.post(
        "/api/v1/lsp/read",
        &json!({ "workspaceRoot": place.root, "paths": paths }),
    )
    .ok()
    .and_then(|answer| serde_json::from_value(answer["files"].clone()).ok())
    .unwrap_or_default()
}

/// "Ativar" on the machine: the version installed there.
pub(super) fn install(place: &TaskPlace, language: Language) -> Result<String, String> {
    let api = place
        .machine_api()
        .ok_or("this computer's DCC is not running")?;
    let answer = api
        .post(
            "/api/v1/lsp/install",
            &json!({ "language": language.key() }),
        )
        .map_err(|error| error.to_string())?;
    Ok(answer["version"].as_str().unwrap_or_default().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_machine_says_reaches_its_server_framed_and_its_exit_ends_it() {
        let (to_reader, from_machine) = mpsc::channel();
        machines().lock().unwrap().insert(
            "m-test".into(),
            Machine {
                streaming: true,
                routes: HashMap::from([(
                    "lsp-1".to_string(),
                    Route {
                        to_reader,
                        connection: Weak::new(),
                    },
                )]),
            },
        );
        let mut reader = ChannelReader {
            from_machine,
            pending: Vec::new(),
            at: 0,
        };
        deliver(
            "m-test",
            "lsp-message",
            r#"{"id":"lsp-1","message":{"jsonrpc":"2.0","method":"ação"}}"#,
        );
        // Another server's word is not this one's.
        deliver("m-test", "lsp-message", r#"{"id":"lsp-2","message":{}}"#);
        deliver("m-test", "lsp-exit", r#"{"id":"lsp-1"}"#);
        let mut wire = Vec::new();
        reader.read_to_end(&mut wire).unwrap();
        let mut cursor = io::Cursor::new(wire);
        let message = dcc_infra::lsp::read_message(&mut cursor).unwrap().unwrap();
        assert_eq!(message["method"], "ação");
        assert!(dcc_infra::lsp::read_message(&mut cursor).unwrap().is_none());
        machines().lock().unwrap().remove("m-test");
    }

    #[test]
    fn a_task_of_a_machine_needs_its_dcc_to_start_a_server() {
        let place = TaskPlace::of("dcc-machine://m-1/home/dcc/app", None).unwrap();
        let started = launch(&place, Language::TypeScript, Box::new(|_| {}));
        assert!(started.is_err());
    }
}
