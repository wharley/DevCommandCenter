//! What a computer whose Browser this machine's tasks use hears, as a
//! subscription on its channel: the pages to open (`browser-open`), the
//! requests that ended (`browser-gone`) and its pages' operations
//! (`browser-op`). While it is open the computer is here.

use dcc_remote::frames::{Frame, StreamEvent};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc};

use super::borrowed::{borrowed, event_of, Holder};
use crate::http_api::{native_browser_bridge, BridgeOpKind};

pub const PATH: &str = "/api/v1/browser-lend/calls";
pub const OPEN: &str = "browser-open";
pub const GONE: &str = "browser-gone";
pub const OP: &str = "browser-op";

pub fn is_calls(path: &str) -> bool {
    path.split('?').next() == Some(PATH)
}

fn named(path: &str, key: &str) -> String {
    path.split_once('?')
        .into_iter()
        .flat_map(|(_, query)| url::form_urlencoded::parse(query.as_bytes()))
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.trim().chars().take(80).collect())
        .unwrap_or_default()
}

/// Whether someone waits for its answer.
pub fn awaited(kind: &BridgeOpKind) -> bool {
    !matches!(
        kind,
        BridgeOpKind::EvalDetached { .. } | BridgeOpKind::Navigate { .. } | BridgeOpKind::Reload
    )
}

pub async fn stream(path: String, id: u64, tx: mpsc::Sender<Frame>) {
    // Before listening: no operation falls between the two.
    let mut ops = native_browser_bridge().subscribe();
    let computer = named(&path, "computer");
    let computer = if computer.is_empty() {
        "the user's computer"
    } else {
        &computer
    };
    let mut listening = borrowed().listen(computer, &named(&path, "client"));
    loop {
        let (event, data): (&str, Value) = tokio::select! {
            call = listening.calls.recv() => match call {
                Some(call) => event_of(call),
                None => return,
            },
            op = ops.recv() => match op {
                Ok(op) if borrowed().holder(op.token) == Holder::Here(listening.id) => {
                    if awaited(&op.kind) {
                        borrowed().asked(op.op_id, op.token);
                    }
                    let Ok(data) = serde_json::to_value(&op) else {
                        continue;
                    };
                    (OP, data)
                }
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            },
        };
        let frame = Frame::Evt(StreamEvent {
            id,
            event: event.into(),
            data,
            seq: None,
        });
        if tx.send(frame).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subscription_names_the_computer_and_the_running_dcc() {
        let path = "/api/v1/browser-lend/calls?computer=Mac%20da%20Ana&client=c-1";
        assert!(is_calls(path));
        assert!(!is_calls("/api/v1/browser-lend/surface"));
        assert_eq!(named(path, "computer"), "Mac da Ana");
        assert_eq!(named(path, "client"), "c-1");
    }

    #[tokio::test]
    async fn only_the_pages_of_that_computer_send_it_their_operations() {
        let (tx, mut rx) = mpsc::channel(8);
        let mac = tokio::spawn(stream(format!("{PATH}?client=c-stream"), 9, tx));
        while borrowed().computer().is_none() {
            tokio::task::yield_now().await;
        }
        let close = std::sync::Arc::new(|_| {});
        borrowed().lend(8_801, ("w-st".into(), "s-st".into()), "c-stream", close);
        let bridge = native_browser_bridge();
        bridge.fire(8_800, BridgeOpKind::Reload).unwrap();
        bridge.fire(8_801, BridgeOpKind::Reload).unwrap();
        let Some(Frame::Evt(event)) = rx.recv().await else {
            panic!("the operation");
        };
        assert_eq!((event.id, event.event.as_str()), (9, OP));
        assert_eq!(event.data["token"], 8_801);
        assert_eq!(event.data["kind"], "reload");
        mac.abort();
        let _ = mac.await;
        assert_eq!(borrowed().holder(8_801), Holder::Away);
        borrowed().closed(8_801);
    }
}
