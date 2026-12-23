//! Whether a machine's agents may use this Mac's iOS Simulator
//! (`/api/v1/machines/:id/simulator`).

use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi, encode};

/// Reading asks Xcode, which may take a few seconds the first time.
const WITHIN: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct MachineSimulator {
    pub allowed: bool,
    /// This Mac has simulators (Xcode is installed).
    pub simulators: bool,
}

impl DesktopApi {
    fn simulator_call(
        &self,
        method: &str,
        id: &str,
        body: Option<serde_json::Value>,
    ) -> Result<MachineSimulator, ApiError> {
        let value = self.request_waiting(
            method,
            &format!("/api/v1/machines/{}/simulator", encode(id)),
            body.as_ref(),
            WITHIN,
        )?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    pub fn machine_simulator(&self, id: &str) -> Result<MachineSimulator, ApiError> {
        self.simulator_call("GET", id, None)
    }

    pub fn set_machine_simulator(
        &self,
        id: &str,
        allowed: bool,
    ) -> Result<MachineSimulator, ApiError> {
        self.simulator_call("PUT", id, Some(json!({ "allowed": allowed })))
    }
}
