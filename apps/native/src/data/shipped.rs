//! Whether a merged task's work is live, asked of the computer that has it;
//! which tasks wait and which were told is `dcc_tauri::task_shipped`, the
//! same on a computer without a window.

use dcc_infra::forge::github_shipped::ShippedRead;
use serde_json::json;

use crate::data::desktop_api::{ApiError, DesktopApi};

pub use dcc_tauri::task_shipped::{Entry, Kept, Next, ShippedStore, next};

impl DesktopApi {
    /// Where the task's pull request stands on its way out (GitHub).
    pub fn pull_request_shipped(
        &self,
        checkout: &str,
        number: u32,
    ) -> Result<ShippedRead, ApiError> {
        let value = self.request_waiting(
            "POST",
            "/api/v1/git/pr-shipped",
            Some(&json!({ "workspaceRoot": checkout, "number": number })),
            std::time::Duration::from_secs(60),
        )?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }
}
