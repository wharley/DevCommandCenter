//! DevTools over the browser's own pipe (`--remote-debugging-pipe`): it
//! reads DCC's messages on fd 3 and writes its own on fd 4, each one JSON
//! ending in a NUL. No port is opened, so nothing else on the machine — an
//! agent's shell included — can drive this browser around DCC's approvals
//! and audit; and it dies with DCC (`PR_SET_PDEATHSIG` on Linux).

use std::collections::HashMap;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::pipe;
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};

use crate::chrome_cdp::ChromeCdpError;

pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// A screenshot of a 2x page is a few MB; nothing DCC asks for is near this.
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

/// What DCC sends its own browser: the page operations, the tabs, the
/// page's events and its picture for a watching panel. Nothing that reads
/// or changes cookies, storage or the network. Files only through DCC's own
/// folders: downloads land in one, and a file field gets only what the
/// person sent (`files.rs`).
const ALLOWED_METHODS: &[&str] = &[
    "Browser.close",
    "Browser.getVersion",
    "Browser.grantPermissions",
    "Browser.setDownloadBehavior",
    "DOM.setFileInputFiles",
    "Emulation.setDeviceMetricsOverride",
    "Emulation.setFocusEmulationEnabled",
    "Emulation.setUserAgentOverride",
    "Input.dispatchKeyEvent",
    "Input.dispatchMouseEvent",
    "Input.insertText",
    // Only a deploy's own cookies, from the access header the person kept.
    "Network.setCookies",
    "Page.captureScreenshot",
    "Page.enable",
    "Page.getLayoutMetrics",
    "Page.handleJavaScriptDialog",
    "Page.navigate",
    "Page.reload",
    "Page.screencastFrameAck",
    "Page.setInterceptFileChooserDialog",
    "Page.setLifecycleEventsEnabled",
    "Page.startScreencast",
    "Page.stopScreencast",
    "Runtime.evaluate",
    "Target.attachToTarget",
    "Target.closeTarget",
    "Target.createTarget",
    "Target.getTargetInfo",
    "Target.setDiscoverTargets",
];

pub fn is_allowed(method: &str) -> bool {
    ALLOWED_METHODS.binary_search(&method).is_ok()
}

/// One event of the browser: `{ method, params, sessionId? }`.
pub type Event = Value;

type Waiters = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ChromeCdpError>>>>>;

pub struct PipeCdp {
    outgoing: mpsc::UnboundedSender<Vec<u8>>,
    waiters: Waiters,
    next_id: AtomicU64,
    closed: Arc<AtomicBool>,
}

/// The browser process and its DevTools pipe.
pub struct Launched {
    pub child: Child,
    pub cdp: PipeCdp,
    pub events: mpsc::UnboundedReceiver<Event>,
}

/// Starts `executable` with `args` (which must include
/// `--remote-debugging-pipe`) and its DevTools on fds 3 and 4.
pub fn launch(executable: &Path, args: &[String]) -> std::io::Result<Launched> {
    // DCC writes, the browser reads (its fd 3).
    let (to_browser, browser_reads) = pipe_pair()?;
    // The browser writes (its fd 4), DCC reads.
    let (browser_writes, from_browser) = pipe_pair()?;
    let (read_fd, write_fd) = (browser_reads.as_raw_fd(), browser_writes.as_raw_fd());
    let mut command = Command::new(executable);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // The caller reads it (why the browser did not start).
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if libc::dup2(read_fd, 3) < 0 || libc::dup2(write_fd, 4) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            #[cfg(target_os = "linux")]
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    // The browser holds its own copies now.
    drop((browser_reads, browser_writes));
    let sender = pipe::Sender::from_owned_fd(to_browser)?;
    let receiver = pipe::Receiver::from_owned_fd(from_browser)?;
    let (cdp, events) = PipeCdp::over(sender, receiver);
    Ok(Launched { child, cdp, events })
}

/// A pipe as (write end, read end), both above fd 10 and close-on-exec:
/// the browser's end reaches it only through the `dup2` to 3 or 4 (which
/// clears the flag on the copy), and never sits on 3 or 4 already.
fn pipe_pair() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: `fds` has room for both ends.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let high = |fd: i32| {
        // SAFETY: `fd` was just opened here; it is closed once copied.
        let moved = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) };
        let error = std::io::Error::last_os_error();
        unsafe { libc::close(fd) };
        if moved < 0 {
            return Err(error);
        }
        // SAFETY: a fresh descriptor owned here only.
        Ok(unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(moved) })
    };
    let read = high(fds[0]);
    let write = high(fds[1]);
    Ok((write?, read?))
}

impl PipeCdp {
    fn over(
        mut sender: pipe::Sender,
        receiver: pipe::Receiver,
    ) -> (Self, mpsc::UnboundedReceiver<Event>) {
        let (outgoing, mut queue) = mpsc::unbounded_channel::<Vec<u8>>();
        let (events, inbox) = mpsc::unbounded_channel();
        let waiters: Waiters = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));

        let writer_closed = closed.clone();
        tokio::spawn(async move {
            while let Some(mut message) = queue.recv().await {
                message.push(0);
                if sender.write_all(&message).await.is_err() {
                    break;
                }
            }
            writer_closed.store(true, Ordering::SeqCst);
        });
        let reader_waiters = waiters.clone();
        let reader_closed = closed.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(receiver);
            let mut message = Vec::new();
            loop {
                message.clear();
                match reader.read_until(0, &mut message).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                if message.last() == Some(&0) {
                    message.pop();
                }
                if message.len() > MAX_MESSAGE_BYTES {
                    continue;
                }
                let Ok(value) = serde_json::from_slice::<Value>(&message) else {
                    continue;
                };
                if value.get("id").is_some() {
                    answer(&reader_waiters, value);
                } else if value.get("method").is_some() {
                    let _ = events.send(value);
                }
            }
            reader_closed.store(true, Ordering::SeqCst);
            for (_, waiter) in reader_waiters.lock().unwrap().drain() {
                let _ = waiter.send(Err(ChromeCdpError::Closed));
            }
        });
        (
            Self {
                outgoing,
                waiters,
                next_id: AtomicU64::new(1),
                closed,
            },
            inbox,
        )
    }

    /// One allowed method, to the browser or to a page session.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, ChromeCdpError> {
        self.call_with(method, params, session, CALL_TIMEOUT).await
    }

    pub async fn call_with(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<Value, ChromeCdpError> {
        if !is_allowed(method) {
            return Err(ChromeCdpError::MethodNotAllowed(method.to_string()));
        }
        if self.is_closed() {
            return Err(ChromeCdpError::Closed);
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut request = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            request["sessionId"] = Value::String(session.to_string());
        }
        let (sender, receiver) = oneshot::channel();
        self.waiters.lock().unwrap().insert(id, sender);
        if self
            .outgoing
            .send(request.to_string().into_bytes())
            .is_err()
        {
            self.waiters.lock().unwrap().remove(&id);
            return Err(ChromeCdpError::Closed);
        }
        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(ChromeCdpError::Closed),
            Err(_) => {
                self.waiters.lock().unwrap().remove(&id);
                Err(ChromeCdpError::Timeout(method.to_string()))
            }
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

fn answer(waiters: &Waiters, message: Value) {
    let Some(id) = message.get("id").and_then(Value::as_u64) else {
        return;
    };
    let Some(waiter) = waiters.lock().unwrap().remove(&id) else {
        return;
    };
    let result = match message.get("error") {
        Some(error) => Err(ChromeCdpError::Remote {
            code: error
                .get("code")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
            message: error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect(),
        }),
        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
    };
    let _ = waiter.send(result);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fake browser on fds 3 and 4: answers `{"echo": method, "session"}`,
    /// sends one event before each answer, and holds a call asking `hold`.
    pub(crate) const FAKE_BROWSER: &str = r#"
import os, json, sys
inp = os.fdopen(3, 'rb', buffering=0); out = os.fdopen(4, 'wb', buffering=0)
buf = b''
while True:
    chunk = inp.read(65536)
    if not chunk: break
    buf += chunk
    while b'\0' in buf:
        raw, buf = buf.split(b'\0', 1)
        req = json.loads(raw)
        if req.get('params', {}).get('hold'): continue
        out.write(json.dumps({'method': 'Page.loadEventFired', 'params': {}, 'sessionId': req.get('sessionId')}).encode() + b'\0')
        if req['method'] == 'Page.navigate':
            out.write(json.dumps({'id': req['id'], 'error': {'code': -32000, 'message': 'Cannot navigate'}}).encode() + b'\0')
        else:
            out.write(json.dumps({'id': req['id'], 'result': {'echo': req['method'], 'session': req.get('sessionId'), 'args': sys.argv[1:]}}).encode() + b'\0')
"#;

    pub(crate) fn fake_browser() -> std::io::Result<Launched> {
        launch(
            Path::new("python3"),
            &[
                "-I".into(),
                "-c".into(),
                FAKE_BROWSER.into(),
                "--remote-debugging-pipe".into(),
            ],
        )
    }

    #[test]
    fn the_list_is_sorted_so_lookup_is_exact() {
        assert!(ALLOWED_METHODS.windows(2).all(|pair| pair[0] < pair[1]));
        // Cookies, storage and the network stay out of reach; files only
        // through DCC's folders, set by the host itself.
        for method in [
            "Network.getCookies",
            "Storage.getCookies",
            "Fetch.enable",
            "Page.setDownloadBehavior",
            "IO.read",
        ] {
            assert!(!is_allowed(method), "{method}");
        }
    }

    #[tokio::test]
    async fn answers_and_events_come_back_over_the_pipe() {
        let mut launched = fake_browser().unwrap();
        let answer = launched
            .cdp
            .call("Runtime.evaluate", json!({}), Some("S1"))
            .await
            .unwrap();
        assert_eq!(answer["echo"], "Runtime.evaluate");
        assert_eq!(answer["session"], "S1");
        assert_eq!(answer["args"], json!(["--remote-debugging-pipe"]));
        let event = launched.events.recv().await.unwrap();
        assert_eq!(event["method"], "Page.loadEventFired");
        assert_eq!(event["sessionId"], "S1");
        let error = launched
            .cdp
            .call("Page.navigate", json!({}), None)
            .await
            .unwrap_err();
        assert!(
            matches!(error, ChromeCdpError::Remote { code: -32000, .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_method_off_the_list_never_leaves_and_a_dead_browser_closes() {
        let mut launched = fake_browser().unwrap();
        assert!(matches!(
            launched
                .cdp
                .call("Network.getCookies", json!({}), None)
                .await,
            Err(ChromeCdpError::MethodNotAllowed(_))
        ));
        let held = launched.cdp.call_with(
            "Runtime.evaluate",
            json!({ "hold": true }),
            None,
            Duration::from_millis(300),
        );
        // A method that is held times out without touching others.
        let _ = held.await;
        launched.child.kill().await.unwrap();
        let error = launched
            .cdp
            .call_with("Runtime.evaluate", json!({}), None, Duration::from_secs(5))
            .await
            .unwrap_err();
        assert!(matches!(error, ChromeCdpError::Closed), "{error:?}");
        assert!(launched.cdp.is_closed());
    }
}
