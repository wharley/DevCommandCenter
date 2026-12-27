//! An agent's month against its limit (`dcc_core::domain::agent_budget`):
//! read for the conversation's limit card (`room_limits`), off the UI
//! thread; past it, its turns wait and "Continuar mesmo assim" lets it go
//! on until the month ends.

use chrono::Local;
use dcc_core::domain::agent_budget::{AgentSpend, month_start};
use serde_json::json;

use crate::data::agent_place::own;
use crate::data::desktop_api::{ApiError, DesktopApi, encode};

impl DesktopApi {
    /// "Continuar mesmo assim".
    pub fn let_agent_past_limit(&self, agent_id: &str) -> Result<(), ApiError> {
        self.post(
            &format!("/api/v1/agents/{}/limit-override", encode(own(agent_id))),
            &json!({}),
        )
        .map(|_| ())
    }
}

/// The agent's month from DCC's database.
pub(crate) fn read_month(agent_id: &str) -> Option<(AgentSpend, Option<String>)> {
    let db = crate::data::loader::database_path();
    let repo = dcc_infra::db::SqliteSessionRepo::open_read_only(&db).ok()?;
    let spend = repo
        .agent_spend_since(agent_id, &month_start(Local::now()))
        .ok()?;
    let override_month = repo
        .load_resident_agent(agent_id)
        .ok()
        .flatten()
        .and_then(|agent| agent.limit_override_month);
    Some((spend, override_month))
}
