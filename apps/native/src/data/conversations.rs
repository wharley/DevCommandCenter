//! Conversations without a project (`dcc_core::domain::no_project`): started
//! here or on a machine, in a folder of their own. Blocking: call it off the
//! UI thread.

use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, CreatedTask, DesktopApi, encode};

/// The task is a conversation without a project (nothing of Git shows).
pub fn is_conversation(project_id: Option<&str>) -> bool {
    project_id.is_some_and(dcc_core::domain::no_project::is_conversation)
}

/// A DCC there from before conversations has no route for them.
const MACHINE_OLD: &str =
    "O DCC da máquina é antigo demais para conversar sem projeto; atualize a máquina em Máquinas.";

/// Where a conversation's files are, and how many it made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub root_path: String,
    pub files: usize,
}

fn decode<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    /// Starts one on `machine` (none: this computer), listed as `name` until
    /// its first message names it.
    pub fn start_conversation(
        &self,
        machine: Option<&str>,
        name: &str,
    ) -> Result<CreatedTask, ApiError> {
        let body = json!({ "name": name });
        let Some(machine) = machine else {
            return decode(self.post("/api/v1/conversations", &body)?);
        };
        let path = format!("/api/v1/machines/{}/conversations", encode(machine));
        let created = self.post(&path, &body).map_err(|error| {
            if error.to_string().contains("HTTP 404") {
                ApiError::Failed(MACHINE_OLD.into())
            } else {
                error
            }
        })?;
        super::machine_lists::read_now(machine);
        decode(created)
    }

    /// The machine a conversation started from anywhere goes to: with this
    /// Mac only as a screen, the one chosen last.
    pub fn conversation_place(&self) -> Option<String> {
        let screen = self.screen_only().ok()?;
        screen.on.then_some(screen.machine).flatten()
    }

    /// Names its folder after the first request, before its session starts.
    /// This and the next ask the computer the conversation runs on
    /// (`TaskPlace::api_of_task`).
    pub fn name_conversation_folder(&self, task_id: &str, request: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/conversations/{}/folder", encode(task_id)),
            &json!({ "request": request }),
        )
        .map(|_| ())
    }

    pub fn conversation_folder(&self, task_id: &str) -> Result<Folder, ApiError> {
        decode(self.get(&format!("/api/v1/conversations/{}/folder", encode(task_id)))?)
    }
}
