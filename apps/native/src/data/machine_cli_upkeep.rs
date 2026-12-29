//! A machine keeping its own agent CLIs current (`crate::cli_upkeep` in
//! dcc-server): what the corner card and Provedores read of it, and the
//! "Atualizar" that asks for a pass now. A DCC on the machine older than
//! this answers 404: there the update still runs in its terminal.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::desktop_api::{ApiError, DesktopApi};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum UpkeepRow {
    /// Updates as soon as no task runs there.
    Waiting,
    Updating,
    Updated {
        version: String,
    },
    Failed {
        message: String,
    },
    /// The machine cannot tell how it was installed: its terminal updates it.
    Manual,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpkeepEntry {
    pub installed: String,
    pub latest: String,
    #[serde(flatten)]
    pub row: UpkeepRow,
    pub round: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Upkeep {
    /// The machine keeps them current itself.
    pub auto: bool,
    pub checking: bool,
    /// An update waits for the task running there.
    pub busy: bool,
    pub round: u64,
    pub entries: BTreeMap<String, UpkeepEntry>,
}

impl Upkeep {
    /// Something there still moves: worth reading again soon.
    pub fn moving(&self) -> bool {
        self.checking
            || self
                .entries
                .values()
                .any(|entry| matches!(entry.row, UpkeepRow::Waiting | UpkeepRow::Updating))
    }

    /// What the corner card shows: what is not done yet, what got done
    /// since `since` (the round when the card asked) and what the card saw
    /// waiting (`seen`); not what the machine did long before anyone
    /// looked, nor what only its terminal updates.
    pub fn shown(
        &self,
        since: u64,
        seen: &std::collections::HashSet<String>,
    ) -> Vec<(String, UpkeepEntry)> {
        self.entries
            .iter()
            .filter(|(id, entry)| match entry.row {
                UpkeepRow::Manual => false,
                UpkeepRow::Updated { .. } => entry.round > since || seen.contains(*id),
                _ => true,
            })
            .map(|(id, entry)| (id.clone(), entry.clone()))
            .collect()
    }
}

/// An older DCC on the machine: it does not keep them itself.
fn older(error: ApiError) -> Result<Option<Upkeep>, ApiError> {
    match error {
        ApiError::Failed(text) if text == "HTTP 404" || text.contains("not available remotely") => {
            Ok(None)
        }
        error => Err(error),
    }
}

fn decode(value: serde_json::Value) -> Result<Option<Upkeep>, ApiError> {
    serde_json::from_value(value)
        .map(Some)
        .map_err(|error| ApiError::Failed(error.to_string()))
}

impl DesktopApi {
    /// How far this API's machine got; `None` from an older DCC there.
    pub fn machine_cli_upkeep(&self) -> Result<Option<Upkeep>, ApiError> {
        self.get("/api/v1/machine/cli-upkeep")
            .map_or_else(older, decode)
    }

    /// A pass there now. The card's look when the app opens reads a check
    /// of the last minutes again; the person's "Atualizar" (`force`)
    /// checks anew.
    pub fn ask_machine_cli_upkeep(&self, force: bool) -> Result<Option<Upkeep>, ApiError> {
        self.post(
            "/api/v1/machine/cli-upkeep",
            &serde_json::json!({ "force": force }),
        )
        .map_or_else(older, decode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_card_shows_what_moves_and_what_it_saw_done() {
        let upkeep: Upkeep = serde_json::from_value(json!({
            "auto": true, "checking": false, "busy": true, "round": 3,
            "entries": {
                "claude_code": { "installed": "2.1.348", "latest": "2.1.352", "state": "waiting", "round": 3 },
                "codex": { "installed": "0.98.0", "latest": "0.99.1", "state": "updated", "version": "0.99.1", "round": 3 },
                "cursor": { "installed": "1", "latest": "2", "state": "updated", "version": "2", "round": 1 },
                "grok": { "installed": "1", "latest": "2", "state": "failed", "message": "sem rede", "round": 1 },
                "droid": { "installed": "1", "latest": "2", "state": "manual", "round": 3 },
                "gemini": { "installed": "1", "latest": "2", "state": "updated", "version": "2", "round": 1 },
            },
        }))
        .unwrap();
        assert!(upkeep.moving());
        // Gemini was waiting when the card looked: its "Atualizado" stays.
        let seen = ["gemini".to_string()].into_iter().collect();
        let shown: Vec<String> = upkeep
            .shown(2, &seen)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(shown, vec!["claude_code", "codex", "gemini", "grok"]);
        assert_eq!(
            upkeep.entries["grok"].row,
            UpkeepRow::Failed {
                message: "sem rede".into()
            }
        );
    }

    #[test]
    fn an_older_machine_is_none() {
        assert_eq!(older(ApiError::Failed("HTTP 404".into())).unwrap(), None);
        assert!(older(ApiError::TimedOut).is_err());
    }
}
