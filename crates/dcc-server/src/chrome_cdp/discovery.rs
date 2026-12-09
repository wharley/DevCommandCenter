//! Finds the DevTools endpoint of a running Chromium browser or Electron app
//! without relaunching it (technique from trycua/cua, MIT).
//!
//! A browser whose person ticked "Allow remote debugging for this browser
//! instance" (`chrome://inspect/#remote-debugging`, Chrome 144+, Dia) writes
//! `DevToolsActivePort` into its user-data directory: the port and the
//! `/devtools/browser/<id>` path. An Electron app started with
//! `--remote-debugging-port` answers `/json/version` on its own port. Either
//! way the port must be a loopback listener of that very process, so no other
//! program can stand in for the browser the person approved.

use std::path::{Path, PathBuf};

use super::platform;
use super::ChromeCdpError;

/// Chromium products whose remote debugging the person can switch on from
/// the running browser. Anything else is reached only through a DevTools
/// port the app itself opened (an Electron app under development).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserFamily {
    Chrome,
    ChromeBeta,
    ChromeDev,
    ChromeCanary,
    Chromium,
    Edge,
    Brave,
    Dia,
    /// Any other app: only a DevTools port it opened at launch.
    Embedded,
}

impl BrowserFamily {
    /// The family of a macOS bundle id or a Linux window class.
    pub fn from_app_id(app_id: &str) -> Self {
        match app_id.to_ascii_lowercase().as_str() {
            "com.google.chrome" | "google-chrome" | "google-chrome-stable" => Self::Chrome,
            "com.google.chrome.beta" | "google-chrome-beta" => Self::ChromeBeta,
            "com.google.chrome.dev" | "google-chrome-unstable" => Self::ChromeDev,
            "com.google.chrome.canary" => Self::ChromeCanary,
            "org.chromium.chromium" | "chromium" | "chromium-browser" => Self::Chromium,
            "com.microsoft.edgemac" | "microsoft-edge" | "microsoft-edge-stable" => Self::Edge,
            "com.brave.browser" | "brave-browser" => Self::Brave,
            "company.thebrowser.dia" => Self::Dia,
            _ => Self::Embedded,
        }
    }

    /// The name the person knows, for messages.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Chrome | Self::ChromeBeta | Self::ChromeDev | Self::ChromeCanary => "Chrome",
            Self::Chromium => "Chromium",
            Self::Edge => "Edge",
            Self::Brave => "Brave",
            Self::Dia => "Dia",
            Self::Embedded => "the app",
        }
    }

    /// The page where the person switches remote debugging on, when the
    /// browser has one. The browser does not open it from outside, so the
    /// person pastes it.
    pub fn setup_url(self) -> Option<&'static str> {
        match self {
            Self::Embedded => None,
            Self::Edge => Some("edge://inspect/#remote-debugging"),
            Self::Brave => Some("brave://inspect/#remote-debugging"),
            _ => Some("chrome://inspect/#remote-debugging"),
        }
    }

    /// The default user-data directory, relative to the home directory.
    fn default_profile(self) -> Option<&'static str> {
        if cfg!(target_os = "macos") {
            Some(match self {
                Self::Chrome => "Library/Application Support/Google/Chrome",
                Self::ChromeBeta => "Library/Application Support/Google/Chrome Beta",
                Self::ChromeDev => "Library/Application Support/Google/Chrome Dev",
                Self::ChromeCanary => "Library/Application Support/Google/Chrome Canary",
                Self::Chromium => "Library/Application Support/Chromium",
                Self::Edge => "Library/Application Support/Microsoft Edge",
                Self::Brave => "Library/Application Support/BraveSoftware/Brave-Browser",
                Self::Dia => "Library/Application Support/Dia/User Data",
                Self::Embedded => return None,
            })
        } else {
            Some(match self {
                Self::Chrome => ".config/google-chrome",
                Self::ChromeBeta => ".config/google-chrome-beta",
                Self::ChromeDev => ".config/google-chrome-unstable",
                Self::Chromium => ".config/chromium",
                Self::Edge => ".config/microsoft-edge",
                Self::Brave => ".config/BraveSoftware/Brave-Browser",
                Self::ChromeCanary | Self::Dia | Self::Embedded => return None,
            })
        }
    }
}

/// Where to open the browser-level DevTools WebSocket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub pid: i32,
    pub family: BrowserFamily,
    pub port: u16,
    /// `/devtools/browser/<id>`.
    pub path: String,
}

impl Endpoint {
    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}{}", self.port, self.path)
    }
}

/// The endpoint of `pid`, proven to belong to it.
pub async fn discover(pid: i32, app_id: &str) -> Result<Endpoint, ChromeCdpError> {
    let family = BrowserFamily::from_app_id(app_id);
    let args = platform::process_args(pid).unwrap_or_default();
    let listening = platform::loopback_listen_ports(pid).map_err(ChromeCdpError::Platform)?;
    let mut no_access = false;
    if let Some(dir) = profile_dir(family, &args)? {
        let found = read_active_port(&dir.join("DevToolsActivePort")).unwrap_or_else(|()| {
            no_access = true;
            None
        });
        if let Some((port, path)) = found {
            if listening.contains(&port) {
                return Ok(Endpoint {
                    pid,
                    family,
                    port,
                    path,
                });
            }
        }
    }
    // No (current) DevToolsActivePort: a port the process opened at launch,
    // asked for its browser WebSocket path.
    for port in listening {
        if let Some(path) = super::http_probe::browser_ws_path(port).await {
            return Ok(Endpoint {
                pid,
                family,
                port,
                path,
            });
        }
    }
    if no_access {
        return Err(ChromeCdpError::NoProfileAccess {
            browser: family.display_name(),
        });
    }
    Err(match family.setup_url() {
        Some(url) => ChromeCdpError::DebuggingOff {
            browser: family.display_name(),
            url,
        },
        None => ChromeCdpError::NoDevToolsPort,
    })
}

/// The user-data directory the process runs with: one absolute
/// `--user-data-dir` wins; none means the product's default; a relative or
/// repeated one is ambiguous and refused.
pub(super) fn profile_dir(
    family: BrowserFamily,
    args: &[String],
) -> Result<Option<PathBuf>, ChromeCdpError> {
    let explicit: Vec<&str> = args
        .iter()
        .filter_map(|arg| arg.strip_prefix("--user-data-dir="))
        .collect();
    match explicit.as_slice() {
        [] => Ok(family
            .default_profile()
            .and_then(|relative| home_dir().map(|home| home.join(relative)))),
        [one] if Path::new(one).is_absolute() => Ok(Some(PathBuf::from(one))),
        _ => Err(ChromeCdpError::AmbiguousProfile),
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

/// `DevToolsActivePort`: exactly a port line and a browser path line.
/// `Err` when the system keeps the profile folder from DCC (macOS asks for
/// Full Disk Access for some browsers' folders).
pub(super) fn read_active_port(file: &Path) -> Result<Option<(u16, String)>, ()> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(parse_active_port(&text)),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => Err(()),
        Err(_) => Ok(None),
    }
}

fn parse_active_port(text: &str) -> Option<(u16, String)> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let port: u16 = lines.next()?.parse().ok().filter(|port| *port != 0)?;
    let path = lines.next()?;
    let id = path.strip_prefix("/devtools/browser/")?;
    let valid = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    (valid && lines.next().is_none()).then(|| (port, path.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_active_port_file_is_a_port_and_a_browser_path() {
        assert_eq!(
            parse_active_port("49497\n/devtools/browser/4b51a800-e783\n"),
            Some((49497, "/devtools/browser/4b51a800-e783".to_string()))
        );
        assert_eq!(parse_active_port("0\n/devtools/browser/x"), None);
        assert_eq!(parse_active_port("9222\n/devtools/page/x"), None);
        assert_eq!(parse_active_port("9222\n/devtools/browser/a b"), None);
        assert_eq!(parse_active_port("9222\n/devtools/browser/x\nextra"), None);
        assert_eq!(parse_active_port("9222"), None);
    }

    #[test]
    fn browsers_are_known_by_bundle_id_or_window_class() {
        assert_eq!(
            BrowserFamily::from_app_id("com.google.Chrome"),
            BrowserFamily::Chrome
        );
        assert_eq!(
            BrowserFamily::from_app_id("company.thebrowser.dia"),
            BrowserFamily::Dia
        );
        assert_eq!(
            BrowserFamily::from_app_id("google-chrome"),
            BrowserFamily::Chrome
        );
        assert_eq!(
            BrowserFamily::from_app_id("com.example.MyElectronApp"),
            BrowserFamily::Embedded
        );
        assert_eq!(BrowserFamily::Embedded.setup_url(), None);
        assert_eq!(
            BrowserFamily::Dia.setup_url(),
            Some("chrome://inspect/#remote-debugging")
        );
    }

    #[test]
    fn one_absolute_user_data_dir_wins_and_anything_unclear_is_refused() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert_eq!(
            profile_dir(
                BrowserFamily::Chrome,
                &args(&["chrome", "--user-data-dir=/tmp/p"])
            )
            .unwrap(),
            Some(PathBuf::from("/tmp/p"))
        );
        assert!(profile_dir(BrowserFamily::Chrome, &args(&["--user-data-dir=rel"])).is_err());
        assert!(profile_dir(
            BrowserFamily::Chrome,
            &args(&["--user-data-dir=/a", "--user-data-dir=/b"])
        )
        .is_err());
        assert_eq!(
            profile_dir(BrowserFamily::Embedded, &args(&["app"])).unwrap(),
            None
        );
    }

    /// A running browser (run with `--ignored`, `DCC_LIVE_PID` and
    /// `DCC_LIVE_APP` set to its pid and bundle id or window class).
    #[tokio::test]
    #[ignore]
    async fn live_discover() {
        let pid: i32 = std::env::var("DCC_LIVE_PID").unwrap().parse().unwrap();
        let app = std::env::var("DCC_LIVE_APP").unwrap();
        match discover(pid, &app).await {
            Ok(endpoint) => eprintln!("{} port {}", endpoint.family.display_name(), endpoint.port),
            Err(error) => eprintln!("{error}"),
        }
    }

    #[test]
    fn without_a_flag_the_product_default_profile_is_used() {
        let dir = profile_dir(BrowserFamily::Chrome, &[]).unwrap().unwrap();
        let expected = if cfg!(target_os = "macos") {
            "Google/Chrome"
        } else {
            "google-chrome"
        };
        assert!(dir.ends_with(expected), "{dir:?}");
    }
}
