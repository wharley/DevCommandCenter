//! The agents' check-in of this computer (`dcc_tauri::check_ins`), for the
//! app's screens.

use std::ops::{Deref, DerefMut};

use dcc_tauri::commands::pr_hub_checkin::PullRequestHubAsked;
use gpui::{App, Global};

pub use dcc_core::domain::check_in::{CheckIn, CheckInKind, STALLED_MINUTES};
pub use dcc_tauri::check_ins::{Running, stalled};

#[derive(Default)]
pub struct CheckIns(dcc_tauri::check_ins::CheckIns);

impl Global for CheckIns {}

impl Deref for CheckIns {
    type Target = dcc_tauri::check_ins::CheckIns;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for CheckIns {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl CheckIns {
    pub fn init(cx: &mut App) {
        cx.set_global(Self::load(Some(crate::prefs::native_file(
            "check-ins.json",
        ))));
    }

    /// `None`: kept in memory only (tests).
    pub fn load(path: Option<std::path::PathBuf>) -> Self {
        Self(dcc_tauri::check_ins::CheckIns::load(path))
    }
}

/// A pull request or an issue of the search as a check-in item.
pub fn asked(kind: CheckInKind, item: &super::pr_hub::Asked) -> CheckIn {
    let item = item.clone();
    dcc_tauri::check_ins::asked(
        kind,
        &PullRequestHubAsked {
            url: item.url,
            number: item.number,
            repository: item.repository,
            title: item.title,
            author: item.author,
            updated_at: item.updated_at,
            project_id: item.project_id,
        },
    )
}
