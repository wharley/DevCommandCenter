//! One DevTools WebSocket to one browser process.
//!
//! Chrome and Dia show "Allow remote debugging?" (and come to the front) for
//! every new browser-level connection, so DCC opens one per browser and keeps
//! it: page sessions are multiplexed on it with flattened `sessionId`s. It is
//! dropped after 30 minutes unused or 8 hours in all, like trycua/cua, and the
//! next use asks the person again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use super::discovery::Endpoint;
use super::{policy, ChromeCdpError};

/// Long enough for the person to see and answer the browser's consent prompt.
pub const CONSENT_TIMEOUT: Duration = Duration::from_secs(120);
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);
pub const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);
pub const AGE_LIMIT: Duration = Duration::from_secs(8 * 60 * 60);
/// A page answer (a screenshot) can be large; anything beyond this is not
/// something the page tools ask for.
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

type Waiters = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, ChromeCdpError>>>>>;

pub struct CdpConnection {
    endpoint: Endpoint,
    /// `None` closes the socket.
    outgoing: mpsc::UnboundedSender<Option<String>>,
    waiters: Waiters,
    next_id: AtomicU64,
    closed: Arc<AtomicBool>,
    opened_at: Instant,
    last_used: Mutex<Instant>,
}

impl CdpConnection {
    /// Connects and waits for the browser to accept: its consent prompt holds
    /// the first answer until the person clicks Allow.
    pub async fn open(endpoint: Endpoint) -> Result<Self, ChromeCdpError> {
        Self::open_with(endpoint, CONSENT_TIMEOUT).await
    }

    async fn open_with(endpoint: Endpoint, consent: Duration) -> Result<Self, ChromeCdpError> {
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let connect =
            tokio_tungstenite::connect_async_with_config(endpoint.url(), Some(config), false);
        let (socket, _) = tokio::time::timeout(consent, connect)
            .await
            .map_err(|_| ChromeCdpError::ConsentNotGiven {
                browser: endpoint.family.display_name(),
            })?
            .map_err(|error| ChromeCdpError::Handshake(error.to_string()))?;
        let (mut sink, mut stream) = socket.split();
        let (outgoing, mut queue) = mpsc::unbounded_channel::<Option<String>>();
        let waiters: Waiters = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));

        let writer_closed = closed.clone();
        tokio::spawn(async move {
            while let Some(Some(text)) = queue.recv().await {
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            writer_closed.store(true, Ordering::SeqCst);
            let _ = sink.close().await;
        });
        let reader_waiters = waiters.clone();
        let reader_closed = closed.clone();
        tokio::spawn(async move {
            while let Some(Ok(message)) = stream.next().await {
                match message {
                    Message::Text(text) => answer(&reader_waiters, &text),
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            reader_closed.store(true, Ordering::SeqCst);
            for (_, waiter) in reader_waiters.lock().unwrap().drain() {
                let _ = waiter.send(Err(ChromeCdpError::Closed));
            }
        });

        let connection = Self {
            endpoint,
            outgoing,
            waiters,
            next_id: AtomicU64::new(1),
            closed,
            opened_at: Instant::now(),
            last_used: Mutex::new(Instant::now()),
        };
        let browser = connection.endpoint.family.display_name();
        match connection
            .call_with("Browser.getVersion", json!({}), None, consent)
            .await
        {
            Ok(_) => Ok(connection),
            Err(ChromeCdpError::Timeout(_)) | Err(ChromeCdpError::Closed) => {
                connection.close();
                Err(ChromeCdpError::ConsentNotGiven { browser })
            }
            Err(error) => {
                connection.close();
                Err(error)
            }
        }
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Sends one allowed method, to the browser or to an attached page
    /// session, and waits for its answer.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, ChromeCdpError> {
        self.call_with(method, params, session, CALL_TIMEOUT).await
    }

    async fn call_with(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
        timeout: Duration,
    ) -> Result<Value, ChromeCdpError> {
        if !policy::is_allowed(method) {
            return Err(ChromeCdpError::MethodNotAllowed(method.to_string()));
        }
        if self.is_closed() {
            return Err(ChromeCdpError::Closed);
        }
        *self.last_used.lock().unwrap() = Instant::now();
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut request = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            request["sessionId"] = Value::String(session.to_string());
        }
        let (sender, receiver) = oneshot::channel();
        self.waiters.lock().unwrap().insert(id, sender);
        if self.outgoing.send(Some(request.to_string())).is_err() {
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

    /// Past its idle or total limit: the next use opens a new one.
    pub fn expired(&self, now: Instant) -> bool {
        let idle = now.saturating_duration_since(*self.last_used.lock().unwrap());
        idle > IDLE_LIMIT || now.saturating_duration_since(self.opened_at) > AGE_LIMIT
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let _ = self.outgoing.send(None);
        for (_, waiter) in self.waiters.lock().unwrap().drain() {
            let _ = waiter.send(Err(ChromeCdpError::Closed));
        }
    }
}

impl Drop for CdpConnection {
    fn drop(&mut self) {
        self.close();
    }
}

/// Routes an answer to its waiter; events (no `id`) are not used yet.
fn answer(waiters: &Waiters, text: &str) {
    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return;
    };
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
    use crate::chrome_cdp::discovery::BrowserFamily;

    /// A fake browser: answers every method with `{"echo": method}` (and the
    /// session it came on), or holds `hold` methods unanswered.
    pub(crate) async fn fake_browser(hold: &'static [&'static str]) -> Endpoint {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                    while let Some(Ok(Message::Text(text))) = socket.next().await {
                        let request: Value = serde_json::from_str(&text).unwrap();
                        let method = request["method"].as_str().unwrap().to_string();
                        if hold.contains(&method.as_str()) {
                            continue;
                        }
                        let reply = if method == "Page.navigate" {
                            json!({ "id": request["id"], "error": { "code": -32000, "message": "Cannot navigate" } })
                        } else {
                            json!({ "id": request["id"], "result": { "echo": method, "session": request["sessionId"] } })
                        };
                        let _ = socket
                            .send(Message::Text(
                                json!({ "method": "Target.event" }).to_string().into(),
                            ))
                            .await;
                        let _ = socket.send(Message::Text(reply.to_string().into())).await;
                    }
                });
            }
        });
        Endpoint {
            pid: 1,
            family: BrowserFamily::Chrome,
            port,
            path: "/devtools/browser/test".into(),
        }
    }

    #[tokio::test]
    async fn answers_reach_their_caller_and_carry_the_page_session() {
        let connection = CdpConnection::open(fake_browser(&[]).await).await.unwrap();
        let result = connection
            .call("Runtime.evaluate", json!({}), Some("S1"))
            .await
            .unwrap();
        assert_eq!(
            result,
            json!({ "echo": "Runtime.evaluate", "session": "S1" })
        );
        let error = connection
            .call("Page.navigate", json!({}), None)
            .await
            .unwrap_err();
        assert!(
            matches!(error, ChromeCdpError::Remote { code: -32000, .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_method_off_the_list_never_leaves() {
        let connection = CdpConnection::open(fake_browser(&[]).await).await.unwrap();
        let error = connection
            .call("Page.bringToFront", json!({}), None)
            .await
            .unwrap_err();
        assert!(matches!(error, ChromeCdpError::MethodNotAllowed(_)));
    }

    #[tokio::test]
    async fn an_unanswered_consent_is_reported_as_such() {
        let endpoint = fake_browser(&["Browser.getVersion"]).await;
        let error = CdpConnection::open_with(endpoint, Duration::from_millis(200))
            .await
            .err()
            .unwrap();
        assert!(
            matches!(error, ChromeCdpError::ConsentNotGiven { browser: "Chrome" }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn limits_expire_an_idle_or_old_connection() {
        let connection = CdpConnection::open(fake_browser(&[]).await).await.unwrap();
        let now = Instant::now();
        assert!(!connection.expired(now));
        assert!(connection.expired(now + IDLE_LIMIT + Duration::from_secs(1)));
        connection.close();
        assert!(connection.is_closed());
        assert!(matches!(
            connection.call("Runtime.evaluate", json!({}), None).await,
            Err(ChromeCdpError::Closed)
        ));
    }
}
