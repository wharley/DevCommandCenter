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

/// An Electron app among the targets, for the agent: whether it opened a
/// DevTools port at launch. A project's app gets one from its dev command
/// (`--remote-debugging-port=0`); the person's installed apps are never
/// restarted for it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ElectronApp {
    pub bundle_id: String,
    pub name: String,
    pub devtools_open: bool,
}

/// One entry per Electron app among `apps` (bundle id, pid, name).
pub fn electron_among<'a>(
    apps: impl IntoIterator<Item = (&'a str, i32, &'a str)>,
) -> Vec<ElectronApp> {
    let mut seen = std::collections::HashSet::new();
    apps.into_iter()
        .filter(|(bundle_id, ..)| seen.insert(bundle_id.to_string()))
        .filter(|(_, pid, _)| {
            platform::executable(*pid).is_some_and(|exe| is_electron_layout(&exe))
        })
        .map(|(bundle_id, pid, name)| ElectronApp {
            bundle_id: bundle_id.to_string(),
            name: name.to_string(),
            devtools_open: devtools_flag(&platform::process_args(pid).unwrap_or_default())
                && !platform::loopback_listen_ports(pid)
                    .unwrap_or_default()
                    .is_empty(),
        })
        .collect()
}

/// An Electron executable: on the Mac its bundle links the Electron
/// framework; on Linux an `app.asar` (or the dev `default_app.asar`) sits
/// in `resources` beside it.
fn is_electron_layout(exe: &std::path::Path) -> bool {
    let Some(dir) = exe.parent() else {
        return false;
    };
    if cfg!(target_os = "macos") {
        return dir.parent().is_some_and(|contents| {
            contents
                .join("Frameworks/Electron Framework.framework")
                .exists()
        });
    }
    [
        "resources/app.asar",
        "resources/default_app.asar",
        "resources/app",
    ]
    .iter()
    .any(|entry| dir.join(entry).exists())
}

fn devtools_flag(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg == "--remote-debugging-port" || arg.starts_with("--remote-debugging-port="))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A running Electron app: `DCC_LIVE_PID`, and `DCC_LIVE_DEVTOOLS`
    /// (`1` when it was started with the flag).
    #[test]
    #[ignore]
    fn live_electron_status() {
        let pid: i32 = std::env::var("DCC_LIVE_PID").unwrap().parse().unwrap();
        let expected = std::env::var("DCC_LIVE_DEVTOOLS").unwrap() == "1";
        let apps = electron_among([("com.github.Electron", pid, "Electron")]);
        println!("{apps:?}");
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].devtools_open, expected);
        assert!(electron_among([("com.apple.Notes", 1, "Notas")]).is_empty());
    }

    #[test]
    fn an_electron_app_is_told_by_its_files_and_its_flag() {
        let dir = tempfile::tempdir().unwrap();
        let exe = if cfg!(target_os = "macos") {
            std::fs::create_dir_all(
                dir.path()
                    .join("X.app/Contents/Frameworks/Electron Framework.framework"),
            )
            .unwrap();
            dir.path().join("X.app/Contents/MacOS/X")
        } else {
            std::fs::create_dir_all(dir.path().join("x/resources")).unwrap();
            std::fs::write(dir.path().join("x/resources/app.asar"), b"").unwrap();
            dir.path().join("x/x")
        };
        assert!(is_electron_layout(&exe));
        assert!(!is_electron_layout(
            &dir.path().join("Other.app/Contents/MacOS/Other")
        ));
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert!(devtools_flag(&args(&[
            "electron",
            ".",
            "--remote-debugging-port=0"
        ])));
        assert!(devtools_flag(&args(&[
            "electron",
            "--remote-debugging-port",
            "9222"
        ])));
        assert!(!devtools_flag(&args(&["electron", ".", "--inspect=9229"])));
    }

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
