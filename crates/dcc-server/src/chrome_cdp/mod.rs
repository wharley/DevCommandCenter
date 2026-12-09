//! Control of the person's own Chromium browser (Chrome, Dia, Edge, Brave)
//! and of Electron apps over the DevTools protocol, so an agent works on a
//! page in the background with the person's accounts. Mac and Linux.
//!
//! Separate from the per-task Browser (WKWebView), which this module never
//! changes. The person switches remote debugging on in their browser and
//! answers its consent prompt; DCC never does either for them.

pub mod connection;
pub mod control;
pub mod discovery;
mod http_probe;
pub mod mcp_tools;
mod page;
mod page_script;
mod platform;
pub mod policy;
pub mod pool;
pub mod setup;
pub mod steps;
pub mod tabs;

pub use connection::CdpConnection;
pub use control::{AllowedWindow, Caller, ChromeControl};
pub use discovery::{BrowserFamily, Endpoint};
pub use page::Key;
pub use pool::BrowserConnections;

/// Errors worded for the agent: each says what happened and what to do.
#[derive(Debug, thiserror::Error)]
pub enum ChromeCdpError {
    #[error(
        "Remote debugging is off in {browser}. Ask the person to paste {url} into {browser}'s address \
         bar and tick \"Allow remote debugging for this browser instance\" ({browser} does not open \
         that page for other apps), then try again"
    )]
    DebuggingOff {
        browser: &'static str,
        url: &'static str,
    },
    #[error(
        "macOS keeps {browser}'s profile folder from DCC, so it cannot find the DevTools port. Ask the \
         person to give Dev Command Center Full Disk Access (System Settings, Privacy and Security), \
         then try again"
    )]
    NoProfileAccess { browser: &'static str },
    #[error(
        "This app has no DevTools port. If it is the Electron app of the project you are working on, \
         restart its dev command with the flag: `electron . --remote-debugging-port=0`, \
         `electron-vite dev --remoteDebuggingPort 0`, or `electron-forge start -- \
         --remote-debugging-port=0` (or `app.commandLine.appendSwitch('remote-debugging-port', '0')` \
         in its main process), then try again. Never restart an app the person installed (Slack, \
         VS Code…) for this: use dcc_computer_* there"
    )]
    NoDevToolsPort,
    #[error(
        "The browser runs with an unclear profile (a relative or repeated --user-data-dir), so DCC \
         cannot tell which DevTools port is the person's"
    )]
    AmbiguousProfile,
    #[error(
        "{browser} did not allow the connection: the person has to click Allow in its \"Allow remote \
         debugging?\" prompt. Tell them it is waiting, then try again"
    )]
    ConsentNotGiven { browser: &'static str },
    #[error("could not open the DevTools connection: {0}")]
    Handshake(String),
    #[error("the browser closed the DevTools connection; try again")]
    Closed,
    #[error("the browser did not answer {0} in time")]
    Timeout(String),
    #[error("{0} is not something DCC sends to a person's browser")]
    MethodNotAllowed(String),
    #[error("the browser refused it: {message}")]
    Remote { code: i64, message: String },
    #[error("could not inspect the browser process: {0}")]
    Platform(String),
}
