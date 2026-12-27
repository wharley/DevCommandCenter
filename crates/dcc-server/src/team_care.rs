//! What goes with a computer's team besides the agents themselves: their
//! routines, watches and triggers, what they proposed and wait on the
//! person for, and who is past the month's limit. A paired desktop reads it
//! with the task list and shows it as its own team's.

use std::path::Path;

use dcc_core::domain::agent::ResidentAgent;
use dcc_core::domain::agent_budget::{month_key, month_start, over_limit};
use dcc_core::domain::agent_change::AgentChange;
use dcc_core::domain::agent_proposal::AgentProposal;
use dcc_core::domain::agent_reply::AgentReply;
use dcc_core::domain::agent_routine::Routine;
use dcc_core::domain::agent_watch::AgentWatch;
use dcc_infra::db::SqliteSessionRepo;
use dcc_tauri::agent_triggers::AgentTriggers;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent_notices::{self, AgentNotice};
use crate::agent_reviews::{self, AgentReview};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TeamCare {
    pub routines: Vec<Routine>,
    pub watches: Vec<AgentWatch>,
    /// `AgentTriggers::to_value`.
    pub triggers: Value,
    pub proposals: Vec<AgentProposal>,
    pub changes: Vec<AgentChange>,
    pub replies: Vec<AgentReply>,
    /// The agents past their month's limit, not let through.
    pub over_limit: Vec<String>,
    /// It works with nobody's window open (`http_api::unattended`): every
    /// trigger and grant of its agents holds there, and it checks the
    /// project's rules on its own tasks. False from a DCC older than this.
    pub works_alone: bool,
    /// The pull request reviews it ran by itself, newest first.
    pub reviews: Vec<AgentReview>,
    /// What it did, or could not do, for its agents' tasks, oldest first.
    pub notices: Vec<AgentNotice>,
}

pub fn read(
    db_path: &Path,
    repo: &SqliteSessionRepo,
    team: &[ResidentAgent],
) -> Result<TeamCare, String> {
    let text = |error: dcc_core::CoreError| error.to_string();
    let now = chrono::Local::now();
    let (since, month) = (month_start(now), month_key(now));
    let mut past = Vec::new();
    for agent in team
        .iter()
        .filter(|agent| agent.monthly_token_limit.is_some())
    {
        let spend = repo.agent_spend_since(&agent.id, &since).map_err(text)?;
        if over_limit(
            &spend,
            agent.monthly_token_limit,
            agent.limit_override_month.as_deref(),
            &month,
        ) {
            past.push(agent.id.clone());
        }
    }
    let dir = db_path.parent();
    let triggers = dir
        .map(|dir| AgentTriggers::load(dir.join("agent-triggers.json")).to_value())
        .unwrap_or_default();
    Ok(TeamCare {
        routines: repo.list_agent_routines().map_err(text)?,
        watches: repo.list_agent_watches().map_err(text)?,
        triggers,
        proposals: repo.waiting_agent_proposals().map_err(text)?,
        changes: repo.waiting_agent_changes().map_err(text)?,
        replies: repo.list_pending_agent_replies().map_err(text)?,
        over_limit: past,
        // Said by the server that answers (`http_api::task_list`).
        works_alone: false,
        reviews: dir.map(agent_reviews::read).unwrap_or_default(),
        notices: dir.map(agent_notices::read).unwrap_or_default(),
    })
}
