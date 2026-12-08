//! A server in a thread (for tests here and in the app), over pipes: it
//! answers the handshake, reports progress, says "x" is wrong wherever
//! a document has an "x", and answers hover, definition, references and
//! completion (with an import added when one item is resolved).

use std::io::{BufReader, PipeReader};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use super::client::{Connection, ServerEvent};
use super::transport::{read_message, write_message};

pub struct Fake {
    pub client_reader: PipeReader,
    pub client_writer: std::io::PipeWriter,
    /// Every method the server got, in order.
    pub seen: Arc<Mutex<Vec<String>>>,
}

pub fn diagnostics_for(text: &str) -> Vec<Value> {
    text.lines()
        .enumerate()
        .flat_map(|(line, content)| {
            content.match_indices('x').map(move |(at, _)| {
                json!({
                    "range": {"start": {"line": line, "character": at},
                              "end": {"line": line, "character": at + 1}},
                    "severity": 1, "code": "X1", "source": "fake",
                    "message": "x is not allowed"
                })
            })
        })
        .collect()
}

pub fn start() -> Fake {
    let (client_reader, server_writer) = std::io::pipe().unwrap();
    let (server_reader, client_writer) = std::io::pipe().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    thread::spawn(move || {
        let mut reader = BufReader::new(server_reader);
        let mut writer = server_writer;
        while let Ok(Some(message)) = read_message(&mut reader) {
            let method = message["method"].as_str().unwrap_or_default().to_string();
            log.lock().unwrap().push(method.clone());
            let reply = |writer: &mut std::io::PipeWriter, value: Value| {
                let _ = write_message(writer, &value);
            };
            match method.as_str() {
                "initialize" => {
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": 9, "method": "workspace/configuration",
                        "params": {"items": [{}, {}]}}),
                    );
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": message["id"],
                        "result": {"capabilities": {"positionEncoding": "utf-8"}}}),
                    );
                }
                "initialized" => {
                    for (kind, pct) in [("begin", 0), ("report", 45), ("end", 100)] {
                        reply(
                            &mut writer,
                            json!({"jsonrpc": "2.0", "method": "$/progress",
                            "params": {"token": "index", "value": {"kind": kind, "title": "Indexing", "percentage": pct}}}),
                        );
                    }
                }
                "textDocument/didOpen" | "textDocument/didChange" => {
                    let doc = &message["params"]["textDocument"];
                    let text = message["params"]["textDocument"]["text"]
                        .as_str()
                        .or_else(|| message["params"]["contentChanges"][0]["text"].as_str())
                        .unwrap_or_default()
                        .to_string();
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
                        "params": {"uri": doc["uri"], "version": doc["version"], "diagnostics": diagnostics_for(&text)}}),
                    );
                }
                // Every symbol is a number, defined at the file's start.
                "textDocument/hover" => {
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": message["id"], "result": {"contents":
                            {"kind": "markdown", "value": "```ts\nconst it: number\n```\nA fake symbol."}}}),
                    );
                }
                "textDocument/definition" => {
                    let uri = &message["params"]["textDocument"]["uri"];
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": message["id"], "result": [{"uri": uri,
                            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}}]}),
                    );
                }
                // The symbol's declaration and the place asked about.
                "textDocument/references" => {
                    let uri = &message["params"]["textDocument"]["uri"];
                    let at = &message["params"]["position"];
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": message["id"], "result": [
                            {"uri": uri, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}},
                            {"uri": uri, "range": {"start": at, "end": {"line": at["line"], "character": at["character"].as_u64().unwrap_or(0) + 1}}}
                        ]}),
                    );
                }
                // Four names; resolving one says what it is, and
                // `cancelSubscription` brings its import along.
                "textDocument/completion" => {
                    let items: Vec<Value> = [("canManage", 10), ("canManageGateways", 10), ("cancelSubscription", 2), ("canRetry", 6)]
                        .iter()
                        .map(|(label, kind)| json!({"label": label, "kind": kind, "data": {"label": label}}))
                        .collect();
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": message["id"], "result": {"isIncomplete": false, "items": items}}),
                    );
                }
                "completionItem/resolve" => {
                    let mut item = message["params"].clone();
                    let label = item["label"].as_str().unwrap_or_default().to_string();
                    item["detail"] = json!(format!("(property) {label}: boolean"));
                    item["documentation"] = json!({"kind": "markdown", "value": "A fake doc."});
                    if label == "cancelSubscription" {
                        item["additionalTextEdits"] = json!([{"newText": "import { cancelSubscription } from './api';\n",
                            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}}]);
                    }
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": message["id"], "result": item}),
                    );
                }
                "shutdown" => {
                    reply(
                        &mut writer,
                        json!({"jsonrpc": "2.0", "id": message["id"], "result": null}),
                    );
                }
                "exit" => return,
                _ => {}
            }
        }
    });
    Fake {
        client_reader,
        client_writer,
        seen,
    }
}

/// A connection to a fresh fake server, and the methods it has seen.
pub fn connect(
    on_event: impl Fn(ServerEvent) + Send + 'static,
) -> (Arc<Connection>, Arc<Mutex<Vec<String>>>) {
    let fake = start();
    let seen = fake.seen.clone();
    (
        Connection::from_streams(fake.client_reader, fake.client_writer, on_event),
        seen,
    )
}
