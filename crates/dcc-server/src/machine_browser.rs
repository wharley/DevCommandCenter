//! "Navegador das tarefas" in "Preparar a máquina": whether this machine's
//! own browser is there and opens inside Chrome's sandbox. Where the kernel
//! keeps user namespaces from programs without an AppArmor profile (Ubuntu
//! 23.10+), it can only once `server_install::browser_sandbox`'s profile for
//! this user's browser is there; that needs root, so the desktop offers
//! "Liberar" over SSH. Then `machine_browser_install` downloads it in the
//! same queue as the agents. Read from the files every time: a reboot, the
//! administrator or a restart of DCC may change them.

use std::path::Path;

use serde::Serialize;

use crate::machine_browser_install::{percent, ready};
use crate::server_install::browser_sandbox::{PROFILE_PATH, RESTRICTION};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum BrowserStep {
    /// The administrator must allow its sandbox once ("Liberar").
    NeedsAdmin,
    /// Allowed, not downloaded yet.
    Missing,
    Waiting,
    Installing {
        /// Of the download; 100 while it is unpacked and tried out.
        percent: u8,
    },
    /// Downloaded and it opened a page inside its sandbox.
    Ready,
    Failed {
        message: String,
    },
}

impl BrowserStep {
    pub fn running(&self) -> bool {
        matches!(self, BrowserStep::Waiting | BrowserStep::Installing { .. })
    }
}

/// Whether the sandbox can start: nothing restricts it, or our profile is
/// there (for this user's browser, whatever the processor).
fn sandbox_allowed(restriction: Option<&str>, profile: Option<&str>, home: &str) -> bool {
    let restricted = restriction.map(str::trim) == Some("1");
    let ours = format!("{home}/.dcc/browser/*/chrome-headless-shell-linux");
    !restricted || profile.is_some_and(|text| text.contains(&ours))
}

/// What the desktop shows, from the queue's step and the disk; `None` off
/// Linux, where the desktop shows no row.
pub fn shown(step: Option<&BrowserStep>) -> Option<BrowserStep> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let home = std::env::var("HOME").ok()?;
    let restriction = std::fs::read_to_string(RESTRICTION).ok();
    let profile = std::fs::read_to_string(PROFILE_PATH).ok();
    let allowed = sandbox_allowed(restriction.as_deref(), profile.as_deref(), &home);
    Some(decide(allowed, Path::new(&home), step))
}

fn decide(allowed: bool, home: &Path, step: Option<&BrowserStep>) -> BrowserStep {
    match step {
        Some(BrowserStep::Waiting) => BrowserStep::Waiting,
        Some(BrowserStep::Installing { .. }) => BrowserStep::Installing {
            percent: percent(home),
        },
        _ if !allowed => BrowserStep::NeedsAdmin,
        _ if ready(home) => BrowserStep::Ready,
        Some(BrowserStep::Failed { message }) => BrowserStep::Failed {
            message: message.clone(),
        },
        _ => BrowserStep::Missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine_browser_install::{dir, executable, VERSION};
    use crate::server_install::browser_sandbox::profile;

    #[test]
    fn only_a_restricting_kernel_without_our_profile_needs_the_administrator() {
        let ours = profile("/home/dcc");
        assert!(sandbox_allowed(None, None, "/home/dcc"));
        assert!(sandbox_allowed(Some("0\n"), None, "/home/dcc"));
        assert!(!sandbox_allowed(Some("1\n"), None, "/home/dcc"));
        assert!(sandbox_allowed(Some("1\n"), Some(&ours), "/home/dcc"));
        // The first profile, written for x86_64 only, still counts.
        let first = ours.replace("linux*", "linux64");
        assert!(sandbox_allowed(Some("1\n"), Some(&first), "/home/dcc"));
        // Written for another user: this one's browser is still blocked.
        assert!(!sandbox_allowed(Some("1\n"), Some(&ours), "/home/ana"));
    }

    #[test]
    fn the_disk_says_it_is_ready_after_a_restart() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert_eq!(decide(false, home, None), BrowserStep::NeedsAdmin);
        assert_eq!(decide(true, home, None), BrowserStep::Missing);
        let failed = BrowserStep::Failed {
            message: "O download parou no meio".into(),
        };
        assert_eq!(decide(true, home, Some(&failed)), failed);
        assert_eq!(
            decide(true, home, Some(&BrowserStep::Waiting)),
            BrowserStep::Waiting
        );
        let Some(exe) = executable(home) else { return };
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        std::fs::write(dir(home).join("ready"), VERSION).unwrap();
        assert_eq!(decide(true, home, None), BrowserStep::Ready);
        // A blocked sandbox wins over a browser on disk: it would not open.
        assert_eq!(decide(false, home, None), BrowserStep::NeedsAdmin);
    }

    #[test]
    fn the_desktop_reads_it_by_its_state() {
        assert_eq!(
            serde_json::to_value(BrowserStep::Installing { percent: 42 }).unwrap(),
            serde_json::json!({ "state": "installing", "percent": 42 })
        );
        assert_eq!(
            serde_json::to_value(BrowserStep::NeedsAdmin).unwrap(),
            serde_json::json!({ "state": "needsAdmin" })
        );
    }
}
