//! The files a message attaches, on their way to the task's machine: this
//! Mac's server sends them (`dcc-server` `machine_files`); the composer asks
//! how each is going.

use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi, encode};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Queued,
    Sending,
    Away,
    There,
    Failed,
}

/// One file, as the server says it is going.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Going {
    /// Where it is on this Mac.
    pub file: String,
    pub state: State,
    pub sent: u64,
    pub total: u64,
    pub seconds_left: Option<u64>,
    /// Where it is on the machine, once there.
    pub path: Option<String>,
    /// Why it cannot go.
    pub code: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    files: Vec<Going>,
}

impl DesktopApi {
    /// How `paths` are going to this API's machine; starts what is not.
    pub fn follow_files(&self, paths: &[String]) -> Result<Vec<Going>, ApiError> {
        let Some(machine) = self.machine() else {
            return Ok(Vec::new());
        };
        let answer = self.of_this_computer().post(
            &format!("/api/v1/machines/{}/files", encode(machine)),
            &json!({ "paths": paths }),
        )?;
        let Answer { files } = Self::decoded(answer)?;
        for file in &files {
            if let Some(path) = &file.path {
                super::machine_attachment::sent(machine, path, &file.file);
            }
        }
        Ok(files)
    }

    /// The person took the file out of the message.
    pub fn cancel_file(&self, path: &str) -> Result<(), ApiError> {
        let Some(machine) = self.machine() else {
            return Ok(());
        };
        self.of_this_computer()
            .post(
                &format!("/api/v1/machines/{}/files/cancel", encode(machine)),
                &json!({ "path": path }),
            )
            .map(|_| ())
    }
}
