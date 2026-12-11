//! A resident agent's own conversation, started the first time something
//! goes to it: its home task (made the first time), a session there on the
//! agent's provider and model, bound to the agent. The phone's message to
//! the team and a pass of the chain (`agent_chain_runtime`) both start it
//! here (`start_for_pass`), so a colleague with no conversation yet no
//! longer waits for the person's click.

use dcc_core::application::{
    close_session, create_workspace_for_repo, CloseSessionInput, CreateWorkspaceForRepoInput,
    StartThreadInput, WorkspaceIsolationMode,
};
use dcc_core::domain::agent::ResidentAgent;
use dcc_core::domain::agent_run::{agent_run_pick, agent_run_runtime, AgentRunError, AgentRunPick};
use dcc_core::domain::project::ProjectId;
use dcc_core::domain::provider::{HealthStatus, ProviderDescriptor};
use dcc_core::domain::session::SessionId;
use dcc_core::domain::workspace::WorkspaceState;
use dcc_core::ports::provider::ProviderRuntimeConfig;
use dcc_core::ports::WorkspaceRepo;
use dcc_infra::db::SqliteWorkspaceRepo;
use dcc_infra::git::CommandGitOps;

use crate::commands::agent_conversation::agent_home_with_state;
use crate::commands::session_commands::start_thread_with_state;
use crate::state::SessionCommandState;

/// Why the conversation could not start.
#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    /// The agent or its home is not there.
    Home(String),
    /// Starting the task or the session failed, as the backend said it.
    Session(String),
    /// DCC's own storage.
    Internal(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Home(error) | Self::Session(error) | Self::Internal(error) => f.write_str(error),
        }
    }
}

/// "Conversa com Dev", as the desktop names it.
pub fn conversation_title(agent: &str) -> String {
    format!("Conversa com {agent}")
}

/// The provider and model picked "where the message is written": what ran
/// last, else the first provider that can run.
pub fn fallback_pick(
    last: Option<(String, Option<String>)>,
    providers: &[ProviderDescriptor],
) -> (Option<String>, Option<String>) {
    if let Some(last) = last {
        return (Some(last.0), last.1);
    }
    let Some(provider) = providers.iter().find(|provider| {
        provider.enabled && !matches!(provider.health, HealthStatus::Unhealthy { .. })
    }) else {
        return (None, None);
    };
    let model = provider
        .models
        .iter()
        .find(|model| model.recommended)
        .or_else(|| provider.models.first())
        .map(|model| model.id.clone());
    (Some(provider.id.0.clone()), model)
}

/// Starts `agent`'s own conversation on `pick`; its session id.
pub async fn start_agent_conversation(
    state: &SessionCommandState,
    agent: &ResidentAgent,
    pick: &AgentRunPick,
    runtime: Option<ProviderRuntimeConfig>,
) -> Result<String, StartError> {
    let home = agent_home_with_state(state, &agent.id)
        .await
        .map_err(StartError::Home)?;
    let repo = SqliteWorkspaceRepo::open(state.db_path())
        .map_err(|error| StartError::Internal(error.to_string()))?;
    let open_home = repo
        .list_workspaces()
        .await
        .map_err(|error| StartError::Internal(error.to_string()))?
        .into_iter()
        .filter(|workspace| workspace.project_id.0 == home.project_id)
        .find(|workspace| {
            !matches!(
                workspace.state,
                WorkspaceState::Archived | WorkspaceState::Completed
            )
        });
    let workspace = match open_home {
        Some(workspace) => workspace,
        None => {
            create_workspace_for_repo(
                &repo,
                &CommandGitOps::new(),
                state,
                CreateWorkspaceForRepoInput {
                    project_id: ProjectId(home.project_id.clone()),
                    workspace_root: home.root_path.clone(),
                    base_branch: "main".into(),
                    name: Some(conversation_title(&agent.name)),
                    isolation_mode: Some(WorkspaceIsolationMode::LocalDirect),
                    context_folders: Vec::new(),
                },
            )
            .await
            .map_err(|error| StartError::Session(error.to_string()))?
            .workspace
        }
    };
    let mut start: StartThreadInput = serde_json::from_value(serde_json::json!({
        "workspaceId": workspace.id,
        "projectId": home.project_id,
        "providerId": pick.provider_id,
        "model": pick.model,
        "title": agent.name,
    }))
    .map_err(|error| StartError::Internal(error.to_string()))?;
    start.provider_runtime = runtime;
    let session = start_thread_with_state(state, start)
        .await
        .map_err(StartError::Session)?
        .session
        .id;
    if let Err(error) = state.bind_session_agent(&session, &agent.id) {
        // Without the binding it would be a plain session with no role.
        let _ = close_session(
            state,
            state,
            state,
            CloseSessionInput {
                session_id: session.clone(),
                delete_history: true,
            },
        )
        .await;
        return Err(StartError::Internal(error.to_string()));
    }
    Ok(session.0)
}

/// A pass of the chain to `agent`, which has no conversation yet: started
/// on its own provider and model, else on what the passing conversation
/// runs, with its own account where its provider has accounts.
pub async fn start_for_pass(
    state: &SessionCommandState,
    from_session: &SessionId,
    agent: &ResidentAgent,
) -> Result<String, String> {
    let providers = crate::commands::provider_commands::list_providers_for_state(state)
        .await?
        .catalog
        .providers;
    let from = state.peek_session(from_session).await.ok().flatten();
    let picked = fallback_pick(
        from.map(|session| (session.provider_id, session.model)),
        &providers,
    );
    let pick = agent_run_pick(
        agent.provider_id.as_deref(),
        agent.model.as_deref(),
        &providers,
        (picked.0.as_deref(), picked.1.as_deref()),
    )
    .map_err(|error| match error {
        AgentRunError::Unavailable => format!("{}'s provider is not available", agent.name),
        AgentRunError::Unhealthy(reason) => reason,
    })?;
    let own_account = (agent.provider_id.as_deref() == Some(pick.provider_id.as_str())
        && providers.iter().any(|provider| {
            provider.id.0 == pick.provider_id && provider.capabilities.supports_accounts
        }))
    .then(|| agent.account_id.clone());
    let runtime = agent_run_runtime(None, own_account).unwrap_or_default();
    start_agent_conversation(state, agent, &pick, Some(runtime))
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn a_conversation_is_named_after_the_agent() {
        assert_eq!(conversation_title("Dev"), "Conversa com Dev");
    }

    #[test]
    fn with_nothing_run_before_the_first_provider_that_can_run_is_picked() {
        let provider = |id: &str, health: Value| -> ProviderDescriptor {
            serde_json::from_value(json!({
                "id": id, "label": id, "description": "",
                "models": [
                    { "id": "a", "label": "a", "description": "", "recommended": false, "effortLevels": [] },
                    { "id": "b", "label": "b", "description": "", "recommended": true, "effortLevels": [] }
                ],
                "capabilities": {
                    "streaming": true, "mcpSupport": "unsupported", "tools": true, "vision": true,
                    "resumable": true, "experimental": false, "canBeDelegationTarget": true,
                    "canRequestDelegation": true, "supportsReadOnlyDelegation": true, "supportsEditDelegation": true
                },
                "health": health, "stable": true
            }))
            .unwrap()
        };
        let providers = [
            provider("cursor", json!({ "Unhealthy": { "reason": "x" } })),
            provider("codex", json!("Healthy")),
        ];
        assert_eq!(
            fallback_pick(None, &providers),
            (Some("codex".into()), Some("b".into()))
        );
        assert_eq!(
            fallback_pick(Some(("claude_code".into(), None)), &providers),
            (Some("claude_code".into()), None)
        );
        assert_eq!(fallback_pick(None, &[]), (None, None));
    }
}
