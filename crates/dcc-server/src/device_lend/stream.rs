//! The calls of this machine's agents, for the Mac that lends its
//! simulator, as a subscription on its channel: `device-call` with each
//! one. While it is open the Mac is here; the channel's end aborts it and
//! the Mac left.

use dcc_remote::frames::{End, Frame, StreamEvent};
use tokio::sync::mpsc;

use super::borrowed::{borrowed, Borrowed};

pub const PATH: &str = "/api/v1/device-lend/calls";
/// The stream's event for a call.
pub const CALL: &str = "device-call";

pub fn is_calls(path: &str) -> bool {
    path.split('?').next() == Some(PATH)
}

/// The Mac's name, in `?computer=`.
fn computer(path: &str) -> String {
    let name: String = path
        .split_once('?')
        .into_iter()
        .flat_map(|(_, query)| url::form_urlencoded::parse(query.as_bytes()))
        .find(|(key, _)| key == "computer")
        .map(|(_, value)| value.trim().chars().take(80).collect())
        .unwrap_or_default();
    if name.is_empty() {
        "Mac".into()
    } else {
        name
    }
}

pub async fn stream(path: String, id: u64, tx: mpsc::Sender<Frame>) {
    if crate::device_tools::has_host() {
        let error = Some("this computer has a simulator of its own".into());
        let _ = tx.send(Frame::End(End { id, error })).await;
        return;
    }
    serve(borrowed(), &path, id, tx).await;
}

async fn serve(borrowed: &'static Borrowed, path: &str, id: u64, tx: mpsc::Sender<Frame>) {
    let mut listening = borrowed.listen(&computer(path));
    while let Some(data) = listening.calls.recv().await {
        let frame = Frame::Evt(StreamEvent {
            id,
            event: CALL.into(),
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
    fn the_calls_are_known_by_their_path_and_name_the_mac() {
        assert!(is_calls(
            "/api/v1/device-lend/calls?computer=Mac%20da%20Ana"
        ));
        assert!(!is_calls("/api/v1/device-lend/calls/1"));
        assert_eq!(computer("/x?computer=Mac+da+Ana"), "Mac da Ana");
        assert_eq!(computer("/x"), "Mac");
    }

    #[tokio::test]
    async fn a_mac_on_the_channel_gets_the_calls_until_it_ends() {
        let borrowed: &'static Borrowed = Box::leak(Box::default());
        let (tx, mut rx) = mpsc::channel(4);
        let mac = tokio::spawn(serve(borrowed, PATH, 7, tx));
        while !borrowed.offered() {
            tokio::task::yield_now().await;
        }
        let call = tokio::spawn(async move { borrowed.call("s-1", "dcc_device_list", None).await });
        let Some(Frame::Evt(event)) = rx.recv().await else {
            panic!("the call");
        };
        assert_eq!((event.id, event.event.as_str()), (7, CALL));
        assert_eq!(event.data["sessionId"], "s-1");
        mac.abort();
        assert!(call.await.unwrap().is_err(), "the Mac left");
    }
}
