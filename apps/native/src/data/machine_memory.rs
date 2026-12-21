//! The memory of the projects this Mac shares with a machine
//! (`/api/v1/machines/:id/memory`, `dcc_server::http_api::memory_status`):
//! asked of the DCC here, which does the exchange. Not found where no memory
//! runs, and the line does not show.

use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi, encode};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Shared {
    Off,
    /// No project is on both sides.
    Apart,
    Away {
        waiting: usize,
    },
    Checking,
    Sending {
        project: String,
        sent: usize,
        total: usize,
    },
    Receiving {
        project: String,
    },
    Failed {
        /// This Mac's memory, not the machine's.
        here: bool,
        /// The last exchange that went well, in Unix seconds.
        last: Option<i64>,
    },
    Current {
        projects: Vec<String>,
        checked: i64,
    },
}

impl DesktopApi {
    pub fn machine_memory(&self, machine: &str) -> Result<Shared, ApiError> {
        read(self.get(&path(machine))?)
    }

    pub fn share_machine_memory(&self, machine: &str, on: bool) -> Result<Shared, ApiError> {
        read(self.post(&path(machine), &json!({ "on": on }))?)
    }
}

fn path(machine: &str) -> String {
    format!("/api/v1/machines/{}/memory", encode(machine))
}

fn read(value: serde_json::Value) -> Result<Shared, ApiError> {
    serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
}
