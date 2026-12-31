//! How the routes reach the browser's host: what a panel of another
//! computer asks of a task's tab, answered on the host's own loop.

use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use super::person::Act;
use super::tabs::Scope;
use super::views::Watching;

pub enum Command {
    /// A panel starts watching the task's tab (opening `url` in it). Its
    /// error is what the panel shows instead (`{ "step", "message" }`).
    View {
        scope: Scope,
        /// Where the page goes now (an address the person or a terminal
        /// asked for).
        url: Option<String>,
        /// Where a tab that shows nothing yet goes (the task's last page).
        fallback: Option<String>,
        size: (u32, u32),
        reply: oneshot::Sender<Result<Watching, Value>>,
    },
    Unview {
        id: u64,
    },
    Act {
        scope: Scope,
        acts: Vec<Act>,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    /// The person's files for the page's file field (`chooser`).
    Files {
        scope: Scope,
        chooser: i64,
        files: Vec<(String, Vec<u8>)>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// Arms (`Some(true)`), disarms or reads the agent's control of the
    /// task's page: `{ armed, remainingMs }`.
    Control {
        scope: Scope,
        armed: Option<bool>,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    /// A watched tab's title, read on the host's tick.
    Title {
        scope: Scope,
        title: String,
    },
    /// A waiting test's page on the person's phone.
    Phone(super::phone::PhoneStep),
    /// A finished download: its name and where it is.
    Download {
        id: String,
        reply: oneshot::Sender<Option<(String, PathBuf)>>,
    },
}

static SENDER: OnceLock<mpsc::UnboundedSender<Command>> = OnceLock::new();

pub fn channel() -> mpsc::UnboundedReceiver<Command> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let _ = SENDER.set(sender);
    receiver
}

/// `false` where no browser runs (the Mac, or the plugin).
pub fn send(command: Command) -> bool {
    SENDER
        .get()
        .is_some_and(|sender| sender.send(command).is_ok())
}

/// Asks the host and waits for its answer; `None` when no host runs.
pub async fn ask<T>(make: impl FnOnce(oneshot::Sender<T>) -> Command) -> Option<T> {
    let (reply, answer) = oneshot::channel();
    if !send(make(reply)) {
        return None;
    }
    answer.await.ok()
}
