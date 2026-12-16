//! A machine's task, asked of this computer (the phone, or anything else
//! on this API that does not know it runs elsewhere): its prompts, queue,
//! steering, stop, answers, events and delivery go to the machine, and its
//! event stream is the machine's. The app on this computer already asks
//! the machine itself (`/api/v1/machines/:id/proxy`); the phone keeps
//! talking to this computer, which is what it is paired with.
//!
//! The machine's events carry the same sequences as the mirror here
//! (`machine_mirror`), so a phone moving between the two never sees a gap
//! or a repeat.
use std::pin::Pin;

use axum::body::{to_bytes, Body};
use axum::http::Request;
use axum::middleware::Next;

use super::machine_tasks::{follow_task, id};
use super::*;
use crate::machine_link::StreamItem;
use crate::machine_mirror::{self, MirroredTask};

#[derive(Debug, PartialEq, Eq)]
enum Target {
    Session(String),
    Workspace(String),
}

/// The task a path acts on, when it is one a machine's task answers.
fn target_of(path: &str) -> Option<Target> {
    if let Some(rest) = path.strip_prefix("/api/v1/sessions/") {
        let (session, action) = rest.split_once('/')?;
        let forwarded = matches!(
            action,
            "turns"
                | "queue"
                | "steer"
                | "abort"
                | "respond-permission"
                | "respond-user-input"
                | "usage-limit/resume"
                | "events"
        ) || action.starts_with("queue/");
        return (forwarded && id(session).is_ok()).then(|| Target::Session(session.to_string()));
    }
    let rest = path.strip_prefix("/api/v1/mobile/workspaces/")?;
    let (workspace, action) = rest.split_once('/')?;
    let forwarded = action == "patch" || action == "delivery" || action.starts_with("delivery/");
    (forwarded && id(workspace).is_ok()).then(|| Target::Workspace(workspace.to_string()))
}

/// The mirrored task behind a session or a workspace of this computer.
async fn mirrored(backend: &HttpBackend, target: Target) -> Option<MirroredTask> {
    let path = backend.workspace.db_path.clone();
    tokio::task::spawn_blocking(move || {
        let conn = machine_mirror::open(&path).ok()?;
        let workspace = match target {
            Target::Workspace(workspace) => workspace,
            Target::Session(session) => conn
                .query_row(
                    "SELECT workspace_id FROM dcc_machine_tasks WHERE session_id = ?1
                     UNION SELECT m.workspace_id FROM dcc_machine_tasks m
                        JOIN dcc_sessions s ON s.workspace_id = m.workspace_id
                     WHERE s.id = ?1
                     LIMIT 1",
                    rusqlite::params![session],
                    |row| row.get::<_, String>(0),
                )
                .ok()?,
        };
        machine_mirror::find(&conn, &workspace).ok().flatten()
    })
    .await
    .ok()
    .flatten()
}

pub(super) async fn middleware(
    State(backend): State<Arc<HttpBackend>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let Some(target) = target_of(request.uri().path()) else {
        return next.run(request).await;
    };
    let Some(task) = mirrored(&backend, target).await else {
        return next.run(request).await;
    };
    let method = request.method().as_str().to_string();
    // A read the copy here can answer too, when the machine cannot.
    let fallback = (method == "GET").then(|| {
        let mut again = Request::builder()
            .method(request.method().clone())
            .uri(request.uri().clone());
        for (name, value) in request.headers() {
            again = again.header(name, value);
        }
        let mut again = again.body(Body::empty()).ok();
        if let Some(again) = again.as_mut() {
            *again.extensions_mut() = request.extensions().clone();
        }
        again
    });
    let path = request
        .uri()
        .path_and_query()
        .map(|path| path.as_str().to_string())
        .unwrap_or_default();
    let mut headers = std::collections::BTreeMap::new();
    for name in [CONTENT_TYPE.as_str(), "accept"] {
        if let Some(value) = request.headers().get(name).and_then(|v| v.to_str().ok()) {
            headers.insert(name.to_string(), value.to_string());
        }
    }
    let Ok(body) = to_bytes(request.into_body(), 16 * 1024 * 1024).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "body too large").into_response();
    };
    let answer = backend
        .machines()
        .request_within(
            &task.machine_id,
            &method,
            &path,
            headers,
            body.to_vec(),
            std::time::Duration::from_secs(600),
        )
        .await;
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => {
            if let Some(Some(again)) = fallback {
                return next.run(again).await;
            }
            return HttpApiError::BadGateway(format!("a máquina da tarefa não respondeu: {error}"))
                .into_response();
        }
    };
    // A prompt there: this computer's copy follows it.
    if method == "POST" && (200..300).contains(&answer.status) {
        follow_task(&backend, task.workspace_id.clone()).await;
    }
    let mut response = Response::builder()
        .status(StatusCode::from_u16(answer.status).unwrap_or(StatusCode::BAD_GATEWAY));
    if let Some(kind) = answer.headers.get("content-type") {
        response = response.header(CONTENT_TYPE, kind);
    }
    response
        .body(Body::from(answer.body))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

pub(super) type EventStream =
    Pin<Box<dyn tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>> + Send>>;

/// A mirrored session's live events, from its machine: the same frames
/// the machine's own stream sends.
pub(super) async fn machine_stream(backend: &HttpBackend, session: &str) -> Option<EventStream> {
    id(session).ok()?;
    let task = mirrored(backend, Target::Session(session.to_string())).await?;
    let path = format!("/api/v1/events/stream?sessionId={session}");
    let mut items = backend
        .machines()
        .subscribe(&task.machine_id, &path)
        .await
        .ok()?;
    let stream = async_stream_of(move |send| async move {
        while let Some(StreamItem::Event(event)) = items.recv().await {
            let mut frame = Event::default().event(event.event).data(match event.data {
                Value::String(text) => text,
                other => other.to_string(),
            });
            if let Some(seq) = event.seq {
                frame = frame.id(seq.to_string());
            }
            if send.send(Ok(frame)).is_err() {
                break;
            }
        }
    });
    Some(stream)
}

/// A stream fed by `work` through a channel.
fn async_stream_of<F, Fut>(work: F) -> EventStream
where
    F: FnOnce(tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (send, receive) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(work(send));
    Box::pin(tokio_stream::wrappers::UnboundedReceiverStream::new(
        receive,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_tasks_own_actions_are_forwarded() {
        let session = |s: &str| Some(Target::Session(s.into()));
        assert_eq!(target_of("/api/v1/sessions/s-1/turns"), session("s-1"));
        assert_eq!(target_of("/api/v1/sessions/s-1/queue/q-2"), session("s-1"));
        assert_eq!(
            target_of("/api/v1/sessions/s-1/usage-limit/resume"),
            session("s-1")
        );
        assert_eq!(target_of("/api/v1/sessions/s-1/events"), session("s-1"));
        assert_eq!(
            target_of("/api/v1/mobile/workspaces/w-1/delivery/push"),
            Some(Target::Workspace("w-1".into()))
        );
        assert_eq!(target_of("/api/v1/sessions/search"), None);
        assert_eq!(target_of("/api/v1/sessions/s-1/fork"), None);
        assert_eq!(target_of("/api/v1/sessions/..%2Fx/turns"), None);
        assert_eq!(target_of("/api/v1/mobile/workspaces/w-1/files"), None);
    }
}
