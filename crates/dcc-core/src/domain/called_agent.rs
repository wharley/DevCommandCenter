//! An agent called into a task that lives on another computer: what the
//! call brings, so its conversation there runs as it does here.

use serde::{Deserialize, Serialize};

use super::agent::ResidentAgentDraft;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalledAgent {
    /// Its id on the computer it is from.
    pub id: String,
    #[serde(default)]
    pub preset: Option<String>,
    pub agent: ResidentAgentDraft,
}
