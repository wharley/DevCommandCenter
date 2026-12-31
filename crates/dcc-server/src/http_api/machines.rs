//! The machines this DCC runs tasks on (`crate::machines`), for the app on
//! this computer: the list, pairing from a machine's link (it answers once
//! the person there approved), forgetting one, and `…/proxy/<path>`, which
//! sends a call of this API to the machine's own, through its channel — so
//! the app talks to a remote task the way it talks to a local one, with a
//! prefix. For the operator on this computer only: a paired device never
//! uses this DCC to reach another machine, and the relay does not forward
//! `/api/v1/machines`.
//!
//! `/api/v1/machine` is the other side: this DCC's own card (its name,
//! system and version), which a DCC that paired with it reads.
use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::OriginalUri;
use axum::http::{header, HeaderMap, Method, StatusCode};

use super::*;
use crate::machine_link::LinkError;
use crate::machines::MachineError;

const PROXY: &str = "/proxy";

pub(super) fn routes() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/machine", get(this_machine))
        .route("/api/v1/machines", get(list))
        .route("/api/v1/machines/pair", post(pair))
        .route("/api/v1/machines/:id", axum::routing::delete(remove))
        // As much as the machine's channel carries in one request (a file
        // for a page in its browser).
        .route(
            "/api/v1/machines/:id/proxy/*rest",
            axum::routing::any(proxy).layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/api/v1/machines/:id/terminals/events/stream",
            get(terminal_stream),
        )
        .route("/api/v1/machines/:id/lsp/events/stream", get(lsp_stream))
        .route("/api/v1/machines/:id/events/stream", get(events_stream))
        .route(
            "/api/v1/machines/:id/machine/browser/view",
            get(browser_view),
        )
}

pub(super) fn operator(
    device: &Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<(), HttpApiError> {
    if device.is_some() {
        return Err(HttpApiError::Forbidden(
            "paired devices cannot reach other machines".into(),
        ));
    }
    Ok(())
}

fn failed(error: MachineError) -> HttpApiError {
    match error {
        MachineError::BadLink | MachineError::Itself => {
            HttpApiError::bad_request(error.to_string())
        }
        MachineError::Unknown => HttpApiError::not_found(error.to_string()),
        MachineError::Database(message) => HttpApiError::internal(message),
        MachineError::Link(LinkError::Denied | LinkError::Refused(_)) => {
            HttpApiError::Forbidden(error.to_string())
        }
        MachineError::Link(LinkError::Timeout) => HttpApiError::GatewayTimeout(error.to_string()),
        MachineError::Link(LinkError::Offline) => {
            HttpApiError::ServiceUnavailable(error.to_string())
        }
        MachineError::Link(_) => HttpApiError::BadGateway(error.to_string()),
    }
}

/// The machine's card. `home` is where another DCC may open a shell for one
/// of the app's own commands (installing or signing in an agent's CLI): the
/// only folder outside a task the terminals accept.
async fn this_machine() -> Json<Value> {
    let home = std::env::var("HOME").unwrap_or_default();
    Json(json!({
        "name": crate::machines::this_computer_name(),
        "platform": crate::machines::this_platform(),
        "version": env!("CARGO_PKG_VERSION"),
        "protocolVersion": DCC_HTTP_PROTOCOL_VERSION,
        "home": home,
    }))
}

async fn list(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let registry = backend.machines();
    let machines = registry.list().await.map_err(failed)?;
    let this_computer = registry.this_fingerprint().await.map_err(failed)?;
    Ok(Json(
        json!({ "machines": machines, "thisComputer": this_computer }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairInput {
    /// The `dcc://pair#…` link the machine showed.
    link: String,
    #[serde(default)]
    name: Option<String>,
}

async fn pair(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Json(input): Json<PairInput>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let machine = backend
        .machines()
        .pair(&input.link, input.name, || {})
        .await
        .map_err(failed)?;
    Ok(Json(json!({ "machine": machine })))
}

async fn remove(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, HttpApiError> {
    operator(&device)?;
    let removed = forget_machine(&backend, &id).await?;
    Ok(Json(json!({ "removed": removed })))
}

/// The machine leaves this computer: its channel, routes and tunnels. Its
/// tasks stay on it.
pub(super) async fn forget_machine(backend: &HttpBackend, id: &str) -> Result<bool, HttpApiError> {
    let id = id.to_string();
    super::machine_phones::withdraw(backend, &id).await;
    let removed = backend.machines().remove(&id).await.map_err(failed)?;
    let _ = crate::machine_ssh::forget(&crate::server_install::ssh::ssh_dir(), &id);
    crate::machine_ports::close_all(&id);
    let _ = crate::device_lend::permission::permission().set(&id, false);
    crate::browser_lend::permission::permission().forget_machine(&id);
    crate::machine_direct::forget(&id);
    Ok(removed)
}

/// The path and query a proxied call asks of the machine: what follows
/// `/proxy` in the address it came on.
pub(super) fn proxied_path(uri: &str) -> Option<&str> {
    let at = uri.find(PROXY)? + PROXY.len();
    Some(&uri[at..]).filter(|path| path.starts_with('/'))
}

async fn proxy(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path((id, _rest)): Path<(String, String)>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, HttpApiError> {
    operator(&device)?;
    let address = uri
        .path_and_query()
        .map(|address| address.as_str())
        .unwrap_or_default();
    let path = proxied_path(address).ok_or_else(|| HttpApiError::bad_request("no path"))?;
    let mut forwarded = BTreeMap::new();
    for name in [header::CONTENT_TYPE, header::ACCEPT] {
        if let Some(value) = headers.get(&name).and_then(|value| value.to_str().ok()) {
            forwarded.insert(name.as_str().to_string(), value.to_string());
        }
    }
    // The files of this computer's a prompt names go with it.
    let route = path.split('?').next().unwrap_or_default();
    let body = if super::machine_attachments::carries_prompt(method.as_str(), route) {
        super::machine_attachments::carried(&backend, &id, route, body.to_vec()).await?
    } else {
        body.to_vec()
    };
    let answer = backend
        .machines()
        // The app's own timeout decides: it waits up to minutes for some
        // calls (a provider check), and the channel's pings tell a dead
        // machine sooner.
        .request_within(
            &id,
            method.as_str(),
            path,
            forwarded,
            body,
            std::time::Duration::from_secs(600),
        )
        .await
        .map_err(failed)?;
    let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = answer
        .headers
        .get("content-type")
        .cloned()
        .unwrap_or_else(|| "application/json".to_string());
    Ok((status, [(header::CONTENT_TYPE, content_type)], answer.body).into_response())
}

type MachineEvents = Sse<
    std::pin::Pin<
        Box<dyn tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>> + Send>,
    >,
>;

/// What the machine's terminals print, as the app's dock reads its own
/// (`/api/v1/terminals/events/stream`): the channel's subscription, event by
/// event. It ends when the machine leaves; the dock opens it again.
async fn terminal_stream(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
) -> Result<MachineEvents, HttpApiError> {
    operator(&device)?;
    follow(
        &backend,
        &id,
        crate::remote_terminals::STREAM_PATH.to_string(),
    )
    .await
}

#[derive(Debug, Deserialize)]
struct LspStreamQuery {
    client: String,
}

/// What this app's language servers on the machine say (`lsp_host`). When
/// it ends, the machine stops them; the editor starts them again.
async fn lsp_stream(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<LspStreamQuery>,
) -> Result<MachineEvents, HttpApiError> {
    operator(&device)?;
    let client = url::form_urlencoded::byte_serialize(query.client.as_bytes()).collect::<String>();
    let path = format!("{}?client={client}", crate::lsp_host::STREAM_PATH);
    follow(&backend, &id, path).await
}

/// A task's page in the machine's browser, as a picture for this app's
/// Browser panel (`machine_browser_host::stream`), asked as it came.
async fn browser_view(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Result<MachineEvents, HttpApiError> {
    operator(&device)?;
    let path = format!(
        "{}?{}",
        crate::machine_browser_host::stream::VIEW_PATH,
        query.unwrap_or_default()
    );
    follow(&backend, &id, path).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventsStreamQuery {
    session_id: String,
}

/// One of the machine's conversations as it happens, asked by the machine
/// itself, for the app to read it again on each
/// event. The task list is followed by the server (`machine_lists`).
async fn events_stream(
    State(backend): State<Arc<HttpBackend>>,
    device: Option<axum::Extension<PairedDeviceIdentity>>,
    Path(id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<EventsStreamQuery>,
) -> Result<MachineEvents, HttpApiError> {
    operator(&device)?;
    let session =
        url::form_urlencoded::byte_serialize(query.session_id.as_bytes()).collect::<String>();
    follow(
        &backend,
        &id,
        format!("/api/v1/events/stream?sessionId={session}"),
    )
    .await
}

/// One of the machine's event streams, as server-sent events.
async fn follow(
    backend: &HttpBackend,
    id: &str,
    path: String,
) -> Result<MachineEvents, HttpApiError> {
    use tokio_stream::wrappers::UnboundedReceiverStream;
    use tokio_stream::StreamExt as _;

    let events = backend
        .machines()
        .subscribe(id, &path)
        .await
        .map_err(failed)?;
    let stream = UnboundedReceiverStream::new(events)
        .map_while(|item| match item {
            crate::machine_link::StreamItem::Event(event) => Some(event),
            crate::machine_link::StreamItem::End(_) => None,
        })
        .map(|event| {
            Ok(Event::default()
                .event(event.event)
                .data(event.data.to_string()))
        });
    Ok(Sse::new(Box::pin(stream) as _).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxied_call_keeps_the_machines_path_and_query() {
        assert_eq!(
            proxied_path("/api/v1/machines/m-1/proxy/api/v1/sessions/s/events?after=3"),
            Some("/api/v1/sessions/s/events?after=3")
        );
        assert_eq!(
            proxied_path("/api/v1/machines/m-1/proxy/health"),
            Some("/health")
        );
        assert_eq!(proxied_path("/api/v1/machines/m-1/proxy"), None);
        assert_eq!(proxied_path("/api/v1/machines"), None);
    }

    #[tokio::test]
    async fn a_machines_card_says_where_its_home_is() {
        let Json(card) = this_machine().await;
        assert_eq!(card["home"], std::env::var("HOME").unwrap_or_default());
        assert!(card["version"].as_str().is_some_and(|v| !v.is_empty()));
    }
}
