//! A task proposal's card answers: "Começar", with the brief as the person
//! left it, and "Descartar" (`/api/v1/task-proposals/:id/...`). Blocking:
//! call it off the UI thread.

use serde::Deserialize;
use serde_json::json;

use crate::data::desktop_api::{ApiError, DesktopApi, encode};

/// Where the started task lives: the parent's task for a conversation of
/// its own, or a task of its own in another project (`dcc_open_task`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StartedTask {
    pub workspace_id: String,
    pub child_session_id: Option<String>,
}

impl DesktopApi {
    pub fn start_task_proposal(
        &self,
        id: &str,
        brief: Option<&str>,
    ) -> Result<StartedTask, ApiError> {
        let value = self.post(
            &format!("/api/v1/task-proposals/{}/start", encode(id)),
            &json!({ "brief": brief }),
        )?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    pub fn dismiss_task_proposal(&self, id: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/task-proposals/{}/dismiss", encode(id)),
            &json!({}),
        )
        .map(|_| ())
    }
}
