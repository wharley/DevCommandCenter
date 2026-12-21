//! "Navegador das tarefas" in "Preparar a máquina": whether this machine's
//! own browser can start inside Chrome's sandbox. Where the kernel keeps
//! user namespaces from programs without an AppArmor profile (Ubuntu
//! 23.10+), it can only once `server_install::browser_sandbox`'s profile
//! for this user's browser is there; that needs root, so the desktop
//! offers "Liberar" over SSH. Read from the files every time: a reboot or
//! the administrator may change them.

use serde::Serialize;

use crate::server_install::browser_sandbox::{binary_glob, PROFILE_PATH, RESTRICTION};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum BrowserStep {
    /// The sandbox can start: nothing restricts it, or our profile is there.
    Ready,
    /// The administrator must allow it once ("Liberar").
    NeedsAdmin,
}

/// What this machine says; `None` off Linux, where the desktop shows no row.
pub fn step() -> Option<BrowserStep> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let home = std::env::var("HOME").ok()?;
    let restriction = std::fs::read_to_string(RESTRICTION).ok();
    let profile = std::fs::read_to_string(PROFILE_PATH).ok();
    Some(decide(restriction.as_deref(), profile.as_deref(), &home))
}

fn decide(restriction: Option<&str>, profile: Option<&str>, home: &str) -> BrowserStep {
    let restricted = restriction.map(str::trim) == Some("1");
    let ours = profile.is_some_and(|text| text.contains(&binary_glob(home)));
    if !restricted || ours {
        BrowserStep::Ready
    } else {
        BrowserStep::NeedsAdmin
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server_install::browser_sandbox::profile;

    #[test]
    fn only_a_restricting_kernel_without_our_profile_needs_the_administrator() {
        let ours = profile("/home/dcc");
        assert_eq!(decide(None, None, "/home/dcc"), BrowserStep::Ready);
        assert_eq!(decide(Some("0\n"), None, "/home/dcc"), BrowserStep::Ready);
        assert_eq!(
            decide(Some("1\n"), None, "/home/dcc"),
            BrowserStep::NeedsAdmin
        );
        assert_eq!(
            decide(Some("1\n"), Some(&ours), "/home/dcc"),
            BrowserStep::Ready
        );
        // Written for another user: this one's browser is still blocked.
        assert_eq!(
            decide(Some("1\n"), Some(&ours), "/home/ana"),
            BrowserStep::NeedsAdmin
        );
    }

    #[test]
    fn the_desktop_reads_it_by_its_state() {
        assert_eq!(
            serde_json::to_value(BrowserStep::NeedsAdmin).unwrap(),
            serde_json::json!({ "state": "needsAdmin" })
        );
    }
}
