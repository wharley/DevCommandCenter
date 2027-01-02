//! The agents and their models for the phone's catalog. Reading them asks
//! every agent's CLI (seconds), so the phone gets the last ones known and
//! they are read again behind its answer; a screen that just changed
//! something (signed in, updated a CLI) waits for the new ones.
use super::*;
use dcc_tauri::commands::latest_read::LatestRead;
use dcc_tauri::commands::provider_commands::{list_providers_for_state, ListProvidersOutput};

/// Older than this, the agents are read again behind the answer.
const MAX_AGE: Duration = Duration::from_secs(30);

pub(super) type KnownAgents = LatestRead<ListProvidersOutput>;

/// `agents=known`: the ones last known will do (a paired computer asking
/// for its phone).
#[derive(Debug, Default, Deserialize)]
pub(super) struct AgentsQuery {
    agents: Option<String>,
}

impl AgentsQuery {
    pub(super) fn known(&self) -> bool {
        self.agents.as_deref() == Some("known")
    }
}

/// The agents last known, at once; only the first read is waited for.
pub(super) async fn known(backend: &Arc<HttpBackend>) -> Result<ListProvidersOutput, String> {
    let asked = backend.clone();
    let read = || async move { list_providers_for_state(&asked.sessions).await };
    if let Some(last) = backend.known_agents.known(MAX_AGE, read.clone()) {
        return Ok(last);
    }
    backend.known_agents.fresh(MAX_AGE, read).await
}

/// The agents as they are now, kept for the phone too.
pub(super) async fn fresh(backend: &HttpBackend) -> Result<ListProvidersOutput, String> {
    let now = list_providers_for_state(&backend.sessions).await?;
    backend.known_agents.keep(now.clone());
    Ok(now)
}
