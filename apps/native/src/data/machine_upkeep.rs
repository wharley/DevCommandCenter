//! DCC on a machine reached by SSH (`/api/v1/machines/:id/slots`,
//! `…/update`, `…/rollback`, `…/uninstall`): its version slots and the
//! three things done to them from here.

use crate::i18n::say;
use serde::Deserialize;
use serde_json::{Value, json};

use super::desktop_api::{ApiError, DesktopApi, encode};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Slots {
    pub current: Option<String>,
    pub previous: Option<String>,
}

fn version(value: Value) -> Result<String, ApiError> {
    value
        .get("version")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ApiError::Failed(say("machines.upkeep.noVersion")))
}

/// Whether `theirs` is older than `ours` ("0.3.24" < "0.3.26-local.g1").
pub fn older(theirs: &str, ours: &str) -> bool {
    let parts = |text: &str| -> Vec<u64> {
        text.split(['-', '+'])
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    parts(theirs) < parts(ours)
}

impl DesktopApi {
    pub fn machine_slots(&self, id: &str) -> Result<Slots, ApiError> {
        let value = self.request_waiting(
            "GET",
            &format!("/api/v1/machines/{}/slots", encode(id)),
            None,
            std::time::Duration::from_secs(30),
        )?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    /// To this app's version (the release's latest when that one was
    /// never published); answers the version it runs now.
    pub fn update_machine(&self, id: &str) -> Result<String, ApiError> {
        version(self.request_waiting(
            "POST",
            &format!("/api/v1/machines/{}/update", encode(id)),
            Some(&json!({})),
            std::time::Duration::from_secs(16 * 60),
        )?)
    }

    pub fn rollback_machine(&self, id: &str) -> Result<String, ApiError> {
        version(self.request_waiting(
            "POST",
            &format!("/api/v1/machines/{}/rollback", encode(id)),
            Some(&json!({})),
            std::time::Duration::from_secs(4 * 60),
        )?)
    }

    pub fn uninstall_machine(&self, id: &str) -> Result<(), ApiError> {
        self.request_waiting(
            "POST",
            &format!("/api/v1/machines/{}/uninstall", encode(id)),
            Some(&json!({})),
            std::time::Duration::from_secs(90),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_is_behind_by_its_numbers_only() {
        assert!(older("0.3.24", "0.3.26"));
        assert!(older("0.3.24", "0.3.26-local.g02a577dc.dirty"));
        assert!(older("0.3.9", "0.3.10"));
        assert!(!older("0.3.26", "0.3.26-local.g1"));
        assert!(!older("0.4.0", "0.3.26"));
    }
}
