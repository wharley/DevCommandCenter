//! A machine's task, asked of this computer (the phone, or anything else
//! on this API that does not know it runs elsewhere): its prompts, queue,
//! steering, stop, answers, events and delivery go to the machine, and its
//! event stream is the machine's. The app on this computer already asks
//! the machine itself (`/api/v1/machines/:id/proxy`); the phone keeps
//! talking to this computer, which is what it is paired with.
//!
//! The machine that owns a task is found by the task's or the session's id
//! in the machines' lists followed here (`machine_lists`), whether or not a
//! copy of the task sits here (`docs/PLANO_TAREFAS_NA_MAQUINA.md`, F4).
use std::pin::Pin;

use axum::body::{to_bytes, Body};
use axum::http::Request;
use axum::middleware::Next;

use super::machine_tasks::{follow_task, id};
use super::*;
use crate::machine_link::StreamItem;

#[derive(Debug, PartialEq, Eq)]
enum Target {
    Session(String),
    Workspace(String),
}

/// The task a path acts on, when it is one a machine's task answers.
fn target_of(path: &str) -> Option<Target> {
    // The phone's preview of an image a prompt of the session attached.
    if let Some(rest) = path.strip_prefix("/api/v1/mobile/sessions/") {
        let (session, action) = rest.split_once('/')?;
        return (action == "attachment" && id(session).is_ok())
            .then(|| Target::Session(session.to_string()));
    }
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
    // Every phone read and action of a task: its files, tree, preview,
    // changes, delivery and the question about its PR.
    let rest = path.strip_prefix("/api/v1/mobile/workspaces/")?;
    let (workspace, action) = rest.split_once('/')?;
    (!action.is_empty() && id(workspace).is_ok()).then(|| Target::Workspace(workspace.to_string()))
}

/// A task on a machine: the machine and the task's id (none for a task
/// still to be made there).
struct Owned {
    machine: String,
    workspace: Option<String>,
}

/// The machine that owns the task behind a session or a workspace.
fn owner(target: Target) -> Option<Owned> {
    let lists = super::machine_lists::lists();
    let (machine, workspace) = match target {
        Target::Workspace(workspace) => (lists.machine_of_task(&workspace)?, workspace),
        Target::Session(session) => lists.machine_of_session(&session)?,
    };
    Some(Owned {
        machine,
        workspace: Some(workspace),
    })
}

/// A new task, its creation's progress or a file for it, the phone asks for
/// on a machine (`?machineId=`): that machine's own route answers, with its
/// own projects and folders.
fn asked_of_machine(uri: &axum::http::Uri) -> Option<Owned> {
    let machine = machine_asked(uri)?;
    super::machine_lists::lists()
        .is_paired(&machine)
        .then_some(Owned {
            machine,
            workspace: None,
        })
}

/// The machine a phone's new task, creation or file names, if any.
fn machine_asked(uri: &axum::http::Uri) -> Option<String> {
    let path = uri.path();
    let made_there = path == "/api/v1/mobile/tasks"
        || path == "/api/v1/mobile/attachments"
        || path
            .strip_prefix("/api/v1/mobile/repositories/")
            .and_then(|rest| rest.strip_suffix("/files"))
            // A project's id is its folder, percent-encoded in the path.
            .is_some_and(|repository| !repository.is_empty() && !repository.contains('/'))
        || path
            .strip_prefix("/api/v1/mobile/tasks/")
            .is_some_and(|request| id(request).is_ok());
    if !made_there {
        return None;
    }
    url::form_urlencoded::parse(uri.query()?.as_bytes())
        .find(|(name, _)| name == "machineId")
        .map(|(_, value)| value.into_owned())
}

pub(super) async fn middleware(
    State(backend): State<Arc<HttpBackend>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let task = match asked_of_machine(request.uri()) {
        Some(task) => task,
        None => {
            let Some(target) = target_of(request.uri().path()) else {
                return next.run(request).await;
            };
            let Some(task) = owner(target) else {
                return next.run(request).await;
            };
            task
        }
    };
    let method = request.method().as_str().to_string();
    let carries = super::machine_attachments::carries_prompt(&method, request.uri().path());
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
    // The files of this computer's a prompt names go with it.
    let body = if carries {
        super::machine_attachments::carried(&backend, &task.machine, body.to_vec()).await
    } else {
        body.to_vec()
    };
    let answer = backend
        .machines()
        .request_within(
            &task.machine,
            &method,
            &path,
            headers,
            body,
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
        if let Some(workspace) = task.workspace.clone() {
            follow_task(&backend, workspace).await;
        }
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

/// A machine's session's live events, from its machine: the same frames
/// the machine's own stream sends, from the phone's cursor on. None for a
/// session of this computer; an error when the machine does not answer
/// (never this computer's silent stream in its place).
pub(super) async fn machine_stream(
    backend: &HttpBackend,
    session: &str,
    after: Option<&str>,
) -> Option<Result<EventStream, HttpApiError>> {
    id(session).ok()?;
    let task = owner(Target::Session(session.to_string()))?;
    let mut path = format!("/api/v1/events/stream?sessionId={session}");
    if let Some(after) = after.filter(|after| after.chars().all(|c| c.is_ascii_digit())) {
        path.push_str(&format!("&after={after}"));
    }
    let mut items = match backend.machines().subscribe(&task.machine, &path).await {
        Ok(items) => items,
        Err(error) => {
            return Some(Err(HttpApiError::BadGateway(format!(
                "a máquina da tarefa não respondeu: {error}"
            ))))
        }
    };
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
    Some(Ok(stream))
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
    fn a_new_task_or_file_asked_of_a_machine_goes_there() {
        let asked = |uri: &str| machine_asked(&uri.parse().unwrap());
        let made = "/api/v1/mobile/tasks?machineId=m-1";
        assert_eq!(asked(made).as_deref(), Some("m-1"));
        let creating = "/api/v1/mobile/tasks/0b9a6e5e-8f2e-4d55-9a57-3f1f0c0e6d11?machineId=m-1";
        assert_eq!(asked(creating).as_deref(), Some("m-1"));
        let file = "/api/v1/mobile/attachments?machineId=m-1";
        assert_eq!(asked(file).as_deref(), Some("m-1"));
        let mention = "/api/v1/mobile/repositories/%2Fhome%2Fdcc%2Fapp/files?q=main&machineId=m-1";
        assert_eq!(asked(mention).as_deref(), Some("m-1"));
        // This computer's own: no machine named, or a route of no new task.
        assert_eq!(asked("/api/v1/mobile/tasks"), None);
        assert_eq!(asked("/api/v1/mobile/catalog?machineId=m-1"), None);
    }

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
        for action in ["files", "tree", "preview", "pr-ask"] {
            assert_eq!(
                target_of(&format!("/api/v1/mobile/workspaces/w-1/{action}")),
                Some(Target::Workspace("w-1".into()))
            );
        }
        assert_eq!(target_of("/api/v1/mobile/workspaces/w-1/"), None);
        assert_eq!(
            target_of("/api/v1/mobile/workspaces/w-1/file"),
            Some(Target::Workspace("w-1".into()))
        );
        assert_eq!(
            target_of("/api/v1/mobile/sessions/s-1/attachment"),
            session("s-1")
        );
        assert_eq!(target_of("/api/v1/mobile/sessions/s-1/other"), None);
    }
}
