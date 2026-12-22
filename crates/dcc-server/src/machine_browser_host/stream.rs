//! The picture of a task's tab for another computer's Browser panel, as a
//! subscription on its channel: `frame` (a JPEG in base64 and the page size
//! it shows), `page` (address, title, loading), `failed`, `fileChooser`,
//! `download`, then `closed` when the tab goes. When the browser cannot run
//! here the one event is `unavailable`, with the step that fixes it.

use std::collections::HashMap;

use dcc_remote::frames::{End, Frame, StreamEvent};
use serde_json::Value;
use tokio::sync::mpsc;

use super::commands::{self, Command};

pub const VIEW_PATH: &str = "/api/v1/machine/browser/view";

pub fn is_view(path: &str) -> bool {
    path.split('?').next() == Some(VIEW_PATH)
}

/// Leaves the tab when the subscription ends, however it ends (a cancel
/// aborts the task).
struct Leave(Option<u64>);

impl Drop for Leave {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            commands::send(Command::Unview { id });
        }
    }
}

pub async fn stream(path: String, id: u64, tx: mpsc::Sender<Frame>) {
    let query: HashMap<String, String> = path
        .split_once('?')
        .map(|(_, query)| {
            url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default();
    let field = |name: &str| query.get(name).cloned().unwrap_or_default();
    let number = |name: &str, default: u32| field(name).parse().unwrap_or(default);
    let scope = (field("workspaceId"), field("sessionId"));
    let end = |error: Option<String>| Frame::End(End { id, error });
    if scope.0.is_empty() || scope.1.is_empty() {
        let _ = tx
            .send(end(Some("workspaceId and sessionId are needed".into())))
            .await;
        return;
    }
    let url = Some(field("url")).filter(|url| !url.is_empty());
    let fallback = Some(field("fallback")).filter(|url| !url.is_empty());
    let size = (number("width", 1280), number("height", 800));
    let answer = commands::ask(|reply| Command::View {
        scope,
        url,
        fallback,
        size,
        reply,
    })
    .await;
    let event = |name: &str, data: Value| {
        Frame::Evt(StreamEvent {
            id,
            event: name.to_string(),
            data,
            seq: None,
        })
    };
    let mut watching = match answer {
        Some(Ok(watching)) => watching,
        Some(Err(why)) => {
            let _ = tx.send(event("unavailable", why)).await;
            let _ = tx.send(end(None)).await;
            return;
        }
        None => {
            let _ = tx
                .send(end(Some("this machine runs no browser".into())))
                .await;
            return;
        }
    };
    let _leave = Leave(Some(watching.id));
    loop {
        tokio::select! {
            // In order: what happened before the picture changed shows first.
            biased;
            next = watching.events.recv() => {
                let Some((name, data)) = next else { return };
                let closed = name == "closed";
                if tx.send(event(&name, data)).await.is_err() || closed {
                    let _ = tx.send(end(None)).await;
                    return;
                }
            }
            _ = watching.ready.notified() => {
                let frame = watching.frame.lock().ok().and_then(|mut slot| slot.take());
                if let Some(frame) = frame {
                    if tx.send(event("frame", frame)).await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_is_known_by_its_path_alone() {
        assert!(is_view(VIEW_PATH));
        assert!(is_view(
            "/api/v1/machine/browser/view?workspaceId=w&sessionId=s"
        ));
        assert!(!is_view("/api/v1/machine/browser/viewer"));
    }
}
