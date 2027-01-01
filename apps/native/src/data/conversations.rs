//! Conversations without a project (`dcc_core::domain::no_project`): started
//! here or on a machine, in a folder of their own. Blocking: call it off the
//! UI thread.

use serde::Deserialize;
use serde_json::json;

use super::conversation::ThreadStart;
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
    /// The hidden project its session starts with.
    pub project_id: String,
    pub files: usize,
    /// It has code and the person was not asked yet whether to make it a
    /// project. A DCC from before this never offers.
    #[serde(default)]
    pub offer_project: bool,
}

fn decode<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    /// Starts one on `machine` (none: this computer), listed as `name` until
    /// its first message names it. `request` names the folder when what is
    /// going to be asked is known already.
    pub fn start_conversation(
        &self,
        machine: Option<&str>,
        name: &str,
        request: &str,
    ) -> Result<CreatedTask, ApiError> {
        let body = json!({ "name": name, "request": request });
        let Some(machine) = machine else {
            return decode(self.post("/api/v1/conversations", &body)?);
        };
        let path = format!("/api/v1/machines/{}/conversations", encode(machine));
        let created = self.post(&path, &body).map_err(|error| {
            // `machine_tasks::machine_json`'s words for a route not there.
            if error.to_string().contains("the machine answered 404") {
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

    /// What the first message of one in that computer's database starts with.
    pub fn conversation_start(&self, task_id: &str) -> Result<ThreadStart, ApiError> {
        Ok(ThreadStart {
            workspace_id: task_id.to_string(),
            project_id: self.conversation_folder(task_id)?.project_id,
            additional_workspace_ids: Vec::new(),
            name: None,
            auto_named: false,
        })
    }

    pub fn conversation_folder(&self, task_id: &str) -> Result<Folder, ApiError> {
        decode(self.get(&format!("/api/v1/conversations/{}/folder", encode(task_id)))?)
    }

    /// The offer to make it a project was answered: it does not show again.
    pub fn answer_project_offer(&self, task_id: &str) -> Result<(), ApiError> {
        let path = format!("/api/v1/conversations/{}/offer", encode(task_id));
        self.post(&path, &json!({})).map(|_| ())
    }

    /// Makes it the project `name`, in the folder it has.
    pub fn make_conversation_a_project(&self, task_id: &str, name: &str) -> Result<(), ApiError> {
        let path = format!("/api/v1/conversations/{}/project", encode(task_id));
        self.post(&path, &json!({ "name": name })).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::fake_desktop_answers;

    #[test]
    fn a_machine_from_before_conversations_says_it_is_old() {
        let (port, server) = fake_desktop_answers(vec![
            (502, r#"{"error":"the machine answered 404"}"#.into()),
            (502, r#"{"error":"sem espaço em disco"}"#.into()),
        ]);
        let api = DesktopApi::new(port, "k");
        let said = |error: ApiError| error.to_string();
        let start = || api.start_conversation(Some("m"), "Nova conversa", "");
        assert_eq!(said(start().unwrap_err()), MACHINE_OLD);
        assert!(said(start().unwrap_err()).contains("sem espaço em disco"));
        server.join().unwrap();
    }
}
