//! `/json/version` on a loopback port, for an app that opened its DevTools
//! port at launch and wrote no `DevToolsActivePort` (an Electron app started
//! with `--remote-debugging-port=0`). Plain HTTP over TCP, bounded in time
//! and size, and the answer must name a browser socket on that same port.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const PROBE_TIMEOUT: Duration = Duration::from_millis(800);
const MAX_ANSWER_BYTES: usize = 16 * 1024;

/// The `/devtools/browser/<id>` path the port answers with, if it is a
/// DevTools endpoint.
pub async fn browser_ws_path(port: u16) -> Option<String> {
    let answer = tokio::time::timeout(PROBE_TIMEOUT, fetch_version(port))
        .await
        .ok()??;
    ws_path_from_answer(&answer, port)
}

async fn fetch_version(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let request = format!(
        "GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut answer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        answer.extend_from_slice(&chunk[..read]);
        if answer.len() > MAX_ANSWER_BYTES {
            return None;
        }
    }
    String::from_utf8(answer).ok()
}

fn ws_path_from_answer(answer: &str, port: u16) -> Option<String> {
    let (head, body) = answer.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return None;
    }
    let json: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    let url = json.get("webSocketDebuggerUrl")?.as_str()?;
    let rest = url
        .strip_prefix(&format!("ws://127.0.0.1:{port}"))
        .or_else(|| url.strip_prefix(&format!("ws://localhost:{port}")))?;
    let id = rest.strip_prefix("/devtools/browser/")?;
    let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    valid.then(|| rest.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_browser_socket_on_the_same_loopback_port_counts() {
        let answer = |url: &str| {
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{{\"webSocketDebuggerUrl\":\"{url}\"}}")
        };
        assert_eq!(
            ws_path_from_answer(
                &answer("ws://127.0.0.1:49405/devtools/browser/48ec-048a"),
                49405
            ),
            Some("/devtools/browser/48ec-048a".to_string())
        );
        assert_eq!(
            ws_path_from_answer(&answer("ws://127.0.0.1:1/devtools/browser/x"), 49405),
            None
        );
        assert_eq!(
            ws_path_from_answer(&answer("ws://10.0.0.2:49405/devtools/browser/x"), 49405),
            None
        );
        assert_eq!(
            ws_path_from_answer(&answer("ws://127.0.0.1:49405/devtools/page/x"), 49405),
            None
        );
        assert_eq!(
            ws_path_from_answer("HTTP/1.1 404 Not Found\r\n\r\n{}", 49405),
            None
        );
    }

    #[tokio::test]
    async fn a_closed_port_is_not_an_endpoint() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert_eq!(browser_ws_path(port).await, None);
    }
}
