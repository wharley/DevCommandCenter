//! Whether a browser the person may allow has its remote debugging on, for
//! the approval card and the agent's status. It only looks: the process's
//! arguments, its loopback ports and its `DevToolsActivePort`. It never
//! connects, so it never sets off the browser's "Allow remote debugging?".

use serde::Serialize;

use super::discovery::{profile_dir, read_active_port, BrowserFamily};
use super::platform;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DebuggingState {
    /// The browser listens: the agent can reach its pages.
    On,
    /// The person has not ticked the box (or the browser is restarting).
    Off,
    /// macOS keeps the profile folder from DCC: Full Disk Access.
    NoAccess,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserDebugging {
    pub bundle_id: String,
    pub browser: &'static str,
    /// Where the person turns it on, pasted into the browser.
    pub setup_url: &'static str,
    pub state: DebuggingState,
}

/// For a Chromium browser's process; `None` for any other app, Electron
/// included (it opens its port at launch, with no box to tick).
pub fn debugging_state(pid: i32, app_id: &str) -> Option<BrowserDebugging> {
    let family = BrowserFamily::from_app_id(app_id);
    let setup_url = family.setup_url()?;
    let state = state_of(pid, family);
    Some(BrowserDebugging {
        bundle_id: app_id.to_string(),
        browser: family.display_name(),
        setup_url,
        state,
    })
}

fn state_of(pid: i32, family: BrowserFamily) -> DebuggingState {
    let args = platform::process_args(pid).unwrap_or_default();
    let Ok(Some(dir)) = profile_dir(family, &args) else {
        return DebuggingState::Off;
    };
    match read_active_port(&dir.join("DevToolsActivePort")) {
        Err(()) => DebuggingState::NoAccess,
        Ok(None) => DebuggingState::Off,
        Ok(Some((port, _))) => {
            // A file left by a browser that quit says nothing.
            let listening = platform::loopback_listen_ports(pid).unwrap_or_default();
            if listening.contains(&port) {
                DebuggingState::On
            } else {
                DebuggingState::Off
            }
        }
    }
}

/// One entry per browser app among `apps` (bundle id, pid), in order.
pub fn browsers_among<'a>(apps: impl IntoIterator<Item = (&'a str, i32)>) -> Vec<BrowserDebugging> {
    let mut seen = std::collections::HashSet::new();
    apps.into_iter()
        .filter(|(bundle_id, _)| seen.insert(bundle_id.to_string()))
        .filter_map(|(bundle_id, pid)| debugging_state(pid, bundle_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chromium_browsers_have_a_setup() {
        assert!(debugging_state(i32::MAX, "com.apple.Notes").is_none());
        assert!(debugging_state(i32::MAX, "com.github.Electron").is_none());
        let dia = debugging_state(i32::MAX, "company.thebrowser.dia").unwrap();
        assert_eq!(dia.browser, "Dia");
        assert_eq!(dia.setup_url, "chrome://inspect/#remote-debugging");
        let edge = debugging_state(i32::MAX, "com.microsoft.edgemac").unwrap();
        assert_eq!(edge.setup_url, "edge://inspect/#remote-debugging");
    }

    #[test]
    fn the_card_reads_each_browser_once_and_in_camel_case() {
        let browsers = browsers_among([
            ("company.thebrowser.dia", i32::MAX),
            ("company.thebrowser.dia", i32::MAX),
            ("com.apple.Notes", 1),
        ]);
        assert_eq!(browsers.len(), 1);
        let json = serde_json::to_value(&browsers[0]).unwrap();
        assert_eq!(json["setupUrl"], "chrome://inspect/#remote-debugging");
        assert_eq!(json["bundleId"], "company.thebrowser.dia");
        assert!(matches!(
            json["state"].as_str(),
            Some("on" | "off" | "noAccess")
        ));
        assert_eq!(
            serde_json::to_value(DebuggingState::NoAccess).unwrap(),
            "noAccess"
        );
    }
}
