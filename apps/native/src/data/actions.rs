//! The task writes the sidebar makes. A task of this Mac changes in its own
//! database; a task of a machine changes there (`dcc_server::task_actions`,
//! one way for both). Blocking: run off the UI thread.

use std::path::Path;

use serde_json::json;

use crate::data::completion_memory;
use crate::data::desktop_api::{DesktopApi, encode};
use crate::data::task_place::TaskPlace;

pub use dcc_server::task_actions::TaskAction;

/// The i18n key of the toast the desktop shows when an action fails (Tauri
/// rejects with a plain string, so the desktop never shows the backend's
/// text). Moving between sections has none: the backend text is shown.
pub trait ErrorKey {
    fn error_key(&self) -> Option<&'static str>;
}

impl ErrorKey for TaskAction {
    fn error_key(&self) -> Option<&'static str> {
        match self {
            Self::Rename(_) => Some("sidebar.renameWorkspaceError"),
            Self::SetPinned(_) => Some("sidebar.pinWorkspaceError"),
            Self::Snooze(_) => Some("sidebar.snooze.error"),
            Self::Archive | Self::Complete | Self::Restore => None,
        }
    }
}

/// Runs `action` on a task where it lives; a multi-project task changes
/// state as a whole. Completing here also sends the task's memory, in the
/// background (`completion_memory`); a machine does that itself.
pub fn run(
    db_path: &Path,
    task_id: &str,
    bundle_id: Option<&str>,
    action: &TaskAction,
) -> Result<(), String> {
    if let Some(machine) = TaskPlace::machine_of_task(task_id) {
        let api = DesktopApi::load()
            .ok_or_else(|| "the app's server is not running".to_string())?
            .on_machine(&machine);
        api.post(
            &format!("/api/v1/workspaces/{}/action", encode(task_id)),
            &json!({ "action": action, "bundleId": bundle_id }),
        )
        .map_err(|error| error.to_string())?;
        // Its list shows the change now, not at the next read.
        super::machine_lists::read_now(&machine);
        return Ok(());
    }
    let completed = dcc_server::task_actions::run(db_path, task_id, bundle_id, action)?;
    if !completed.is_empty() {
        completion_memory::export_after_completion(completed);
    }
    Ok(())
}
