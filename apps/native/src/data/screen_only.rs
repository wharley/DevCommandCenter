//! "Este Mac só como tela" as this computer's DCC keeps it
//! (`/api/v1/machine/screen-only`): on, this Mac starts no agent and new
//! tasks go to `machine`, the last one chosen.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScreenOnly {
    pub on: bool,
    pub machine: Option<String>,
}

impl DesktopApi {
    pub fn screen_only(&self) -> Result<ScreenOnly, ApiError> {
        let value = self.get("/api/v1/machine/screen-only")?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    pub fn set_screen_only(&self, value: &ScreenOnly) -> Result<(), ApiError> {
        self.request_waiting(
            "PUT",
            "/api/v1/machine/screen-only",
            Some(&json!(value)),
            std::time::Duration::from_secs(5),
        )
        .map(|_| ())
    }
}
