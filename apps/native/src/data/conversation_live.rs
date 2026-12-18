//! A machine's conversation as it happens: its session's events come on
//! the machine's stream (`/api/v1/machines/:id/events/stream`) and each one
//! wakes the conversation to read what is new, as T3's `subscribeThread`
//! follows a thread. The reading itself stays `conversation_source`'s.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;

use super::desktop_api::{DesktopApi, SESSION_STREAM, encode};
use super::sse::{Body, SseFrames};

/// The stream's keep-alive comes every 15 s.
const READ_TIMEOUT: Duration = Duration::from_secs(45);
/// A closed stream is opened again after this.
const RETRY: Duration = Duration::from_secs(3);

/// Follows one conversation of one machine while it is kept.
pub(crate) struct Follower {
    pub machine: String,
    pub session: String,
    stop: Arc<AtomicBool>,
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Wakes `wake` on each event of `session` on `machine`, until dropped or
/// nobody listens to `wake`.
pub(crate) fn follow(machine: &str, session: &str, wake: UnboundedSender<()>) -> Follower {
    let stop = Arc::new(AtomicBool::new(false));
    let follower = Follower {
        machine: machine.to_string(),
        session: session.to_string(),
        stop: stop.clone(),
    };
    let path = format!("{SESSION_STREAM}{}", encode(session));
    let machine = machine.to_string();
    // Tests never reach this computer's running DCC.
    if cfg!(test) {
        return follower;
    }
    super::machine_lists::wake_on_change(Arc::downgrade(&stop), wake.clone());
    thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            if let Some(api) = DesktopApi::load() {
                let opened = api.on_machine(&machine).open_stream(&path, READ_TIMEOUT);
                if let Ok((reader, chunked)) = opened
                    && !read_until_closed(Body::new(reader, chunked), &stop, &wake)
                {
                    return;
                }
            }
            // Read again now: what came while the stream was down.
            if wake.unbounded_send(()).is_err() {
                return;
            }
            thread::sleep(RETRY);
        }
    });
    follower
}

/// Wakes on every event until the stream closes; false once nobody
/// listens or the follower was dropped.
fn read_until_closed(mut body: Body, stop: &AtomicBool, wake: &UnboundedSender<()>) -> bool {
    use std::io::Read;
    let mut frames = SseFrames::default();
    let mut buffer = [0u8; 16 * 1024];
    loop {
        // Keep-alives are comments: every frame is an event.
        let mut woke = false;
        while frames.next_frame().is_some() {
            woke = true;
        }
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        if woke && wake.unbounded_send(()).is_err() {
            return false;
        }
        match body.read(&mut buffer) {
            Ok(0) | Err(_) => return true,
            Ok(read) => frames.feed(&buffer[..read]),
        }
    }
}

/// Keeps following the shown conversation when it is a machine's, and
/// stops when it no longer is.
pub(crate) fn keep_following(
    shown: &super::conversation::Conversation,
    follower: &mut Option<Follower>,
    wake: Option<&UnboundedSender<()>>,
) {
    let machine = shown
        .root_path
        .as_deref()
        .and_then(super::task_place::TaskPlace::machine_of);
    let wanted = machine.zip(shown.session_id.clone());
    let same = match (&wanted, follower.as_ref()) {
        (Some((machine, session)), Some(current)) => {
            current.machine == *machine && current.session == *session
        }
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    *follower = wanted
        .zip(wake)
        .map(|((machine, session), wake)| follow(&machine, &session, wake.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::conversation::Conversation;

    fn shown(root: &str, session: Option<&str>) -> Conversation {
        Conversation {
            root_path: Some(root.into()),
            session_id: session.map(str::to_string),
            ..Conversation::default()
        }
    }

    #[test]
    fn only_a_machines_open_conversation_is_followed() {
        let (wake, _woken) = futures::channel::mpsc::unbounded();
        let mut follower = None;
        let machine = "dcc-machine://m-1/home/dcc/repo";
        keep_following(&shown(machine, Some("s-1")), &mut follower, Some(&wake));
        let first = follower
            .as_ref()
            .map(|f| (f.machine.clone(), f.session.clone()));
        assert_eq!(first, Some(("m-1".into(), "s-1".into())));
        // Another conversation of the task: followed instead.
        keep_following(&shown(machine, Some("s-2")), &mut follower, Some(&wake));
        assert_eq!(follower.as_ref().map(|f| f.session.as_str()), Some("s-2"));
        // No conversation yet, or a task of this Mac: nothing to follow.
        keep_following(&shown(machine, None), &mut follower, Some(&wake));
        assert!(follower.is_none());
        keep_following(
            &shown("/Users/me/repo", Some("s-1")),
            &mut follower,
            Some(&wake),
        );
        assert!(follower.is_none());
    }
}
