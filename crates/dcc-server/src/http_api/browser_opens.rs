//! The agents' `dcc_browser_open` requests, for the native app's Browser.
//! While the native app listens on `GET /api/v1/browser/bridge/opens/stream`
//! it owns them: it gets the requests waiting for the person
//! (`open-requests`, again whenever they change) and the ones a phone or
//! the desktop's panel allowed (`open-approved`), answers with `allow` and
//! `deny` (first answer wins, as everywhere), and confirms the open with
//! its Browser's lifecycle token (`opened`). The desktop's own dialog and
//! panel stay quiet meanwhile. Local clients only, like the rest of the
//! bridge.
use super::browser_bridge::{host, DesktopBrowser};
use super::*;
use tokio::sync::broadcast;

/// How often the waiting requests are read for the stream.
const POLL: Duration = Duration::from_millis(500);

pub struct NativeBrowserOpens {
    approved: broadcast::Sender<Value>,
    /// Pages a machine's own browser opened for its agents.
    shown: broadcast::Sender<Value>,
}

pub fn native_browser_opens() -> &'static NativeBrowserOpens {
    static OPENS: OnceLock<NativeBrowserOpens> = OnceLock::new();
    OPENS.get_or_init(|| NativeBrowserOpens {
        approved: broadcast::channel(16).0,
        shown: broadcast::channel(16).0,
    })
}

impl NativeBrowserOpens {
    /// Whether the native app answers the Browser's open requests now.
    pub fn connected(&self) -> bool {
        self.approved.receiver_count() > 0
    }

    /// Listens as the Browser that opens them: the native app's stream, or
    /// a machine's own browser (`machine_browser_host`).
    pub fn subscribe(&self) -> broadcast::Receiver<Value> {
        self.approved.subscribe()
    }

    /// A request allowed elsewhere, for the native app to open; `false`
    /// when it is not listening.
    pub fn approved(&self, request: Value) -> bool {
        self.approved.send(request).is_ok()
    }

    /// A machine's own browser opened this page for an agent: said there by
    /// that browser, and here once it arrives (with `machine`).
    pub fn shown(&self, page: Value) {
        let _ = self.shown.send(page);
    }

    pub fn subscribe_shown(&self) -> broadcast::Receiver<Value> {
        self.shown.subscribe()
    }
}

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/browser/bridge/opens/stream", get(stream))
        .route("/api/v1/browser/bridge/opens/:id/allow", post(allow))
        .route("/api/v1/browser/bridge/opens/:id/deny", post(deny))
        .route("/api/v1/browser/bridge/opens/:id/opened", post(opened))
        .route("/api/v1/browser/bridge/clicks/:id/allow", post(click_allow))
        .route("/api/v1/browser/bridge/clicks/:id/deny", post(click_deny))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScopeInput {
    workspace_id: String,
    session_id: String,
    #[serde(default)]
    lifecycle_token: Option<u64>,
}

async fn allow(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
    Json(input): Json<ScopeInput>,
) -> Result<Json<Value>, HttpApiError> {
    let request = host(&backend)?
        .open_allow(id, input.workspace_id, input.session_id)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(request))
}

async fn deny(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
    Json(input): Json<ScopeInput>,
) -> Result<Json<Value>, HttpApiError> {
    host(&backend)?
        .open_deny(id, input.workspace_id, input.session_id)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

async fn opened(
    State(backend): State<Arc<HttpBackend>>,
    Path(id): Path<String>,
    Json(input): Json<ScopeInput>,
) -> Result<Json<Value>, HttpApiError> {
    let token = input
        .lifecycle_token
        .ok_or_else(|| HttpApiError::bad_request("browser open lifecycle is required"))?;
    let result = host(&backend)?
        .open_ack(id, input.workspace_id, input.session_id, token)
        .await
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(result))
}

/// "Permitir clique" on a consequential click (`browser_click_approvals`).
async fn click_allow(
    Path(id): Path<String>,
    Json(input): Json<ScopeInput>,
) -> Result<Json<Value>, HttpApiError> {
    crate::browser_click_approvals::browser_click_approvals()
        .answer(&id, &input.workspace_id, &input.session_id, true)
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

async fn click_deny(
    Path(id): Path<String>,
    Json(input): Json<ScopeInput>,
) -> Result<Json<Value>, HttpApiError> {
    crate::browser_click_approvals::browser_click_approvals()
        .answer(&id, &input.workspace_id, &input.session_id, false)
        .map_err(HttpApiError::bad_request)?;
    Ok(Json(json!({ "ok": true })))
}

/// The opens waiting and, beside them, the consequential clicks
/// (`kind: "click"`); the card takes the soonest to expire first.
fn waiting(host: Option<&Arc<dyn DesktopBrowser>>) -> String {
    let mut requests = match host.map(|host| host.open_requests()) {
        Some(Value::Array(requests)) => requests,
        _ => Vec::new(),
    };
    requests.extend(
        crate::browser_click_approvals::browser_click_approvals()
            .pending()
            .into_iter()
            .filter_map(|click| serde_json::to_value(click).ok()),
    );
    // A machine that wants this Mac's simulator (`kind: "simulator"`).
    requests.extend(
        crate::device_lend::permission::permission()
            .pending()
            .into_iter()
            .filter_map(|request| serde_json::to_value(request).ok()),
    );
    // A machine's task that wants to open a page here (`kind: "lend"`).
    requests.extend(
        crate::browser_lend::permission::permission()
            .pending()
            .into_iter()
            .filter_map(|request| serde_json::to_value(request).ok()),
    );
    // Those of the paired machines' tasks, with the machine's name.
    requests.extend(super::machine_requests::waiting_on_card());
    requests.sort_by_key(|request| request["expiresAtMs"].as_u64().unwrap_or(u64::MAX));
    Value::Array(requests).to_string()
}

/// What the stream keeps between frames.
struct Watch {
    host: Option<Arc<dyn DesktopBrowser>>,
    approved: broadcast::Receiver<Value>,
    shown: broadcast::Receiver<Value>,
    tick: tokio::time::Interval,
    last: Option<String>,
}

async fn next_frame(mut watch: Watch) -> Option<(Result<Event, std::convert::Infallible>, Watch)> {
    loop {
        tokio::select! {
            approved = watch.approved.recv() => match approved {
                Ok(request) => {
                    let event = Event::default().event("open-approved").data(request.to_string());
                    return Some((Ok(event), watch));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return None,
            },
            shown = watch.shown.recv() => match shown {
                Ok(page) if page.get("machine").is_some() => {
                    let event = Event::default().event("machine-opened").data(page.to_string());
                    return Some((Ok(event), watch));
                }
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return None,
            },
            _ = watch.tick.tick() => {
                let requests = waiting(watch.host.as_ref());
                if watch.last.as_deref() != Some(requests.as_str()) {
                    watch.last = Some(requests.clone());
                    let event = Event::default().event("open-requests").data(requests);
                    return Some((Ok(event), watch));
                }
            }
        }
    }
}

async fn stream(
    State(backend): State<Arc<HttpBackend>>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let mut tick = tokio::time::interval(POLL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let watch = Watch {
        host: backend.desktop_browser.get().cloned(),
        approved: native_browser_opens().approved.subscribe(),
        shown: native_browser_opens().subscribe_shown(),
        tick,
        last: None,
    };
    Sse::new(futures_util::stream::unfold(watch, next_frame)).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_stream_owns_the_opens_while_it_listens() {
        let opens = NativeBrowserOpens {
            approved: broadcast::channel(4).0,
            shown: broadcast::channel(4).0,
        };
        assert!(!opens.connected());
        assert!(
            !opens.approved(json!({ "requestId": "r-1" })),
            "nobody to open it"
        );
        let mut tick = tokio::time::interval(Duration::from_millis(5));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let watch = Watch {
            host: None,
            approved: opens.approved.subscribe(),
            shown: opens.subscribe_shown(),
            tick,
            last: None,
        };
        assert!(opens.connected());
        // The waiting requests first; the same list is not sent twice.
        let (_, watch) = next_frame(watch).await.unwrap();
        assert_eq!(watch.last.as_deref(), Some("[]"));
        assert!(opens.approved(json!({ "requestId": "r-2" })));
        let (_, watch) = next_frame(watch).await.unwrap();
        assert_eq!(watch.last.as_deref(), Some("[]"));
        drop(watch);
        assert!(!opens.connected());
    }
}
